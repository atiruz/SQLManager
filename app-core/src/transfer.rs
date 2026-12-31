//! Carga y descarga de datos (COPY) y copias de seguridad (pg_dump/pg_restore).
use crate::i18n::{fill, tr};
use super::{db::{describe, Session}, excel, sql};
use anyhow::{bail, Context, Result};
use bytes::Bytes;
use futures_util::{pin_mut, SinkExt, TryStreamExt};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// COPY atómico desde un CSV con cabecera: si una fila falla no se inserta ninguna.
async fn copy_csv(
    session: &Session,
    schema: &str,
    table: &str,
    header: &[String],
    mut data: impl Read,
    delimiter: u8,
) -> Result<u64> {
    if header.is_empty() {
        bail!(tr("El archivo no tiene cabecera"));
    }
    let columns: Vec<String> = header.iter().map(|h| sql::ident(h.trim_start_matches('\u{feff}').trim())).collect();
    let delim = sql::literal(&(delimiter as char).to_string());
    let q = format!(
        "COPY {} ({}) FROM STDIN WITH (FORMAT csv, HEADER true, DELIMITER {delim}, ENCODING 'UTF8')",
        sql::qualified(schema, table),
        columns.join(", ")
    );
    let client = session.extra_connection().await?;
    let sink = client.copy_in::<_, Bytes>(&q).await.map_err(describe)?;
    pin_mut!(sink);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = data.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sink.send(Bytes::copy_from_slice(&buf[..n])).await.map_err(describe)?;
    }
    sink.finish().await.map_err(describe)
}

/// Carga un CSV UTF-8 cuya primera fila nombra las columnas.
pub async fn import_csv(session: &Session, schema: &str, table: &str, file: &Path, delimiter: u8) -> Result<u64> {
    if !delimiter.is_ascii() || matches!(delimiter, b'\n' | b'\r' | b'"' | b'\\') {
        bail!(tr("Delimitador no válido"));
    }
    let header: Vec<String> = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .from_path(file)
        .with_context(|| fill(tr("No se pudo abrir {}"), &[&file.display()]))?
        .headers()?
        .iter()
        .map(str::to_string)
        .collect();
    copy_csv(session, schema, table, &header, std::fs::File::open(file)?, delimiter).await
}

/// Carga una hoja de Excel u ODS; también es atómica.
pub async fn import_sheet(session: &Session, schema: &str, table: &str, file: &Path, sheet: &str) -> Result<u64> {
    let (header, rows) = excel::read_sheet(file, sheet)?;
    let data = excel::to_csv(&header, &rows);
    copy_csv(session, schema, table, &header, data.as_bytes(), b',').await
}

/// Envía a `out` el resultado completo de una consulta, como CSV.
async fn copy_query(session: &Session, query: &str, out: &mut impl Write) -> Result<()> {
    let parts = sql::statements(query);
    let [one] = parts.as_slice() else {
        bail!(tr("La exportación necesita una sola consulta"));
    };
    let client = session.extra_connection().await?;
    // Transacción de solo lectura: exportar nunca debe modificar datos.
    client.batch_execute("BEGIN READ ONLY").await.map_err(describe)?;
    // El salto de línea evita que un comentario final anule el paréntesis.
    let q = format!("COPY ({one}\n) TO STDOUT WITH (FORMAT csv, HEADER true)");
    let stream = client.copy_out(&q).await.map_err(describe)?;
    pin_mut!(stream);
    while let Some(chunk) = stream.try_next().await.map_err(describe)? {
        out.write_all(&chunk)?;
    }
    Ok(out.flush()?)
}

/// Exporta una consulta sin límite de filas, a .xlsx o CSV según la extensión.
pub async fn export_query(session: &Session, query: &str, file: &Path) -> Result<()> {
    if excel::is_spreadsheet(file) {
        let mut data = Vec::new();
        copy_query(session, query, &mut data).await?;
        let mut reader = csv::Reader::from_reader(data.as_slice());
        let headers = reader.headers()?.clone();
        let records = reader.records().collect::<std::result::Result<Vec<_>, _>>()?;
        // En este CSV un campo vacío es casi siempre NULL.
        let rows: Vec<Vec<Option<&str>>> =
            records.iter().map(|r| r.iter().map(|v| Some(v).filter(|v| !v.is_empty())).collect()).collect();
        return excel::write_xlsx(file, &headers.iter().collect::<Vec<_>>(), &rows);
    }
    if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("sql")) {
        let client = session.extra_connection().await?;
        super::db::run(&client, "BEGIN READ ONLY", 0).await?;
        let sets = super::db::run(&client, query.trim().trim_end_matches(';'), usize::MAX).await?;
        let Some(set) = sets.first() else { bail!(tr("La consulta no devuelve filas")) };
        let headers: Vec<&str> = set.columns.iter().map(String::as_str).collect();
        let rows: Vec<Vec<Option<&str>>> = set.rows.iter().map(|r| r.iter().map(Option::as_deref).collect()).collect();
        let table = file.file_stem().map_or_else(|| "tabla".into(), |s| s.to_string_lossy().into_owned());
        return Ok(std::fs::write(file, excel::to_inserts(&table, &headers, &rows))?);
    }
    // Se escribe en un temporal para no dejar a medias el destino.
    let partial = file.with_extension("csv.part");
    let mut out = std::io::BufWriter::new(std::fs::File::create(&partial)?);
    match copy_query(session, query, &mut out).await {
        Ok(()) => Ok(std::fs::rename(&partial, file)?),
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(e)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Tool {
    /// pg_dump en formato personalizado.
    Backup,
    /// pg_restore de un archivo en formato personalizado.
    Restore,
}

/// Prefiere la utilidad de la misma versión mayor que el servidor: una más
/// nueva puede generar órdenes que el servidor no entiende al restaurar.
fn find_tool(name: &str, major: i32) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let same_version = [
        format!("/Applications/Postgres.app/Contents/Versions/{major}/bin"),
        format!("/opt/homebrew/opt/postgresql@{major}/bin"),
        format!("/usr/lib/postgresql/{major}/bin"),
        format!("C:\\Program Files\\PostgreSQL\\{major}\\bin"),
    ];
    let path = std::env::var_os("PATH").unwrap_or_default();
    same_version
        .into_iter()
        .map(PathBuf::from)
        .chain(std::env::split_paths(&path))
        .chain([
            PathBuf::from("/Applications/Postgres.app/Contents/Versions/latest/bin"),
            PathBuf::from("/opt/homebrew/opt/libpq/bin"),
        ])
        .map(|dir| dir.join(&file))
        .find(|p| p.is_file())
        .unwrap_or_else(|| file.into())
}

pub async fn run_tool(session: &Session, tool: Tool, file: &Path) -> Result<String> {
    let p = &session.profile;
    let name = match tool {
        Tool::Backup => "pg_dump",
        Tool::Restore => "pg_restore",
    };
    let mut cmd = tokio::process::Command::new(find_tool(name, session.version / 10000));
    let port = session.tunnel.as_ref().map_or(p.port, |t| t.local_port);
    cmd.args(["--no-password", "--host", &p.host, "--port", &port.to_string(), "--username", &p.user]);
    if session.tunnel.is_some() {
        cmd.env("PGHOSTADDR", "127.0.0.1");
    }
    cmd.env("PGSSLMODE", &p.ssl_mode).env("PGDATABASE", &p.database);
    if !session.password.is_empty() {
        cmd.env("PGPASSWORD", &session.password);
    }
    match tool {
        Tool::Backup => cmd.arg("--format=custom").arg("--file").arg(file),
        // Sin --clean: no borra objetos existentes; todo o nada.
        Tool::Restore => cmd.args(["--single-transaction", "--dbname", &p.database]).arg(file),
    };
    let out = cmd.output().await.with_context(|| fill(tr("No se pudo ejecutar {}"), &[&name]))?;
    if !out.status.success() {
        bail!("{}", fill(tr("{} falló:\n{}"), &[&name, &String::from_utf8_lossy(&out.stderr)]));
    }
    Ok(fill(tr("{} terminó correctamente: {}"), &[&name, &file.display()]))
}
