//! Ejecutar un archivo de script y copiar una tabla entre conexiones.
use crate::i18n::{fill, tr};
use super::{compare, db, db::describe, db::Session, sql};
use anyhow::{bail, Result};
use futures_util::{pin_mut, SinkExt, TryStreamExt};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio_postgres::Client;

/// Sentencias de un archivo. Rechaza lo que solo entiende `psql`.
pub fn script_statements(text: &str) -> Result<Vec<String>> {
    let out: Vec<String> = sql::statements(text.trim_start_matches('\u{feff}')).iter().map(|s| s.to_string()).collect();
    for s in &out {
        let words: Vec<String> = sql::tokens(s)
            .into_iter()
            .filter(|t| !matches!(t.0, sql::Kind::Space | sql::Kind::Comment))
            .map(|t| t.1.to_lowercase())
            .collect();
        if words.first().is_some_and(|w| w == "\\") {
            bail!(tr("El archivo tiene órdenes de psql (empiezan con \\). Ejecútelo con psql."));
        }
        if words.first().is_some_and(|w| w == "copy") && words.iter().any(|w| w == "stdin") {
            bail!(tr("El archivo usa COPY … FROM stdin. Ejecútelo con psql o genere el volcado con INSERT."));
        }
    }
    Ok(out)
}

#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub stop: AtomicBool,
}

pub struct Report {
    pub done: usize,
    pub errors: Vec<String>,
    pub committed: bool,
}

/// Con `atomic` todo va en una transacción y se detiene en el primer error.
pub async fn run_statements(c: &Client, list: &[String], atomic: bool, stop_on_error: bool, progress: Arc<Progress>) -> Result<Report> {
    let mut report = Report { done: 0, errors: Vec::new(), committed: false };
    if atomic {
        db::run(c, "BEGIN", 0).await?;
    }
    for (i, statement) in list.iter().enumerate() {
        if progress.stop.load(Ordering::Relaxed) {
            report.errors.push(tr("Detenido por el usuario").into());
            break;
        }
        match db::run(c, statement, 0).await {
            Ok(_) => report.done += 1,
            Err(e) => {
                if report.errors.len() < 100 {
                    report.errors.push(fill(tr("Sentencia {}: {}"), &[&(i + 1), &format!("{:#}", e)]));
                }
                if atomic || stop_on_error {
                    break;
                }
            }
        }
        progress.done.store(i + 1, Ordering::Relaxed);
    }
    if atomic {
        report.committed = report.errors.is_empty();
        db::run(c, if report.committed { "COMMIT" } else { "ROLLBACK" }, 0).await?;
    } else {
        report.committed = report.done > 0;
    }
    Ok(report)
}

/// Copia estructura (sin claves foráneas) y filas en una sola transacción.
pub async fn copy_table(source: &Session, target: &Session, schema: &str, name: &str, append: bool) -> Result<String> {
    let from = source.extra_connection().await?;
    let to = target.extra_connection().await?;
    let full = sql::qualified(schema, name);
    let snapshot = compare::load(&from, source.version).await?;
    let key = from
        .query_one("SELECT pg_catalog.quote_ident($1) || '.' || pg_catalog.quote_ident($2)", &[&schema, &name])
        .await
        .map_err(describe)?
        .get::<_, String>(0);
    let Some(table) = snapshot.tables.get(&key) else { bail!(tr("Solo se pueden copiar tablas")) };
    let exists: bool = to
        .query_one("SELECT pg_catalog.to_regclass($1) IS NOT NULL", &[&full])
        .await
        .map_err(describe)?
        .get(0);
    if exists && !append {
        bail!(tr("La tabla ya existe en el destino. Marque «Añadir filas si ya existe» para agregar los datos."));
    }
    db::run(&to, "BEGIN", 0).await?;
    let mut skipped = 0;
    if !exists {
        db::run(&to, &format!("CREATE SCHEMA IF NOT EXISTS {}", sql::ident(schema)), 0).await?;
        let columns: Vec<String> = table
            .columns
            .iter()
            .map(|c| {
                // Un `nextval` apunta a una secuencia de origen: se crea otra.
                let serial = c.default.as_deref().is_some_and(|d| d.starts_with("nextval("));
                let mut c = c.clone();
                if serial {
                    c.default = None;
                    c.data_type = match c.data_type.as_str() {
                        "bigint" => "bigserial",
                        "smallint" => "smallserial",
                        _ => "serial",
                    }
                    .into();
                }
                c.clause()
            })
            .collect();
        db::run(&to, &format!("CREATE TABLE {full} ({})", columns.join(", ")), 0).await?;
    }
    let list: Vec<String> = table.columns.iter().filter(|c| c.extra != "generated").map(|c| sql::ident(&c.name)).collect();
    let list = list.join(", ");
    let out = from.copy_out(&format!("COPY (SELECT {list} FROM {full}) TO STDOUT")).await.map_err(describe)?;
    let sink = to.copy_in(&format!("COPY {full} ({list}) FROM STDIN")).await.map_err(describe)?;
    pin_mut!(out);
    pin_mut!(sink);
    while let Some(chunk) = out.try_next().await.map_err(describe)? {
        sink.send(chunk).await.map_err(describe)?;
    }
    let rows = sink.finish().await.map_err(describe)?;
    if !exists {
        // Restricciones e índices después de cargar, que es más rápido.
        for (k, def) in &table.constraints {
            if def.starts_with("FOREIGN KEY") {
                skipped += 1;
            } else {
                db::run(&to, &format!("ALTER TABLE {full} ADD CONSTRAINT {} {def}", sql::ident(k)), 0).await?;
            }
        }
        for def in table.indexes.values() {
            db::run(&to, def, 0).await?;
        }
    }
    // Las secuencias propias continúan después del último valor copiado.
    for c in &table.columns {
        let column = sql::ident(&c.name);
        let q = format!(
            "SELECT pg_catalog.setval(s, m) FROM (SELECT pg_catalog.pg_get_serial_sequence({}, {}) AS s,
                    (SELECT max({column}) FROM {full}) AS m) x WHERE s IS NOT NULL AND m IS NOT NULL",
            sql::literal(&full),
            sql::literal(&c.name)
        );
        if c.extra == "identity" || c.default.as_deref().is_some_and(|d| d.starts_with("nextval(")) {
            db::run(&to, &q, 0).await?;
        }
    }
    db::run(&to, "COMMIT", 0).await?;
    let mut message = fill(tr("Copiadas {} filas a {}"), &[&rows, &full]);
    if skipped > 0 {
        message += &fill(tr(". No se copiaron {} claves foráneas"), &[&skipped]);
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_files_reject_psql_only_syntax() {
        assert_eq!(script_statements("\u{feff}select 1; -- a\nselect ';';").unwrap().len(), 2);
        assert!(script_statements("\\connect x\n").is_err());
        assert!(script_statements("copy t from stdin;\n1\n\\.\n").is_err());
    }
}
