//! Lectura y escritura de hojas de cálculo.
use crate::i18n::{fill, tr};
use anyhow::{bail, Context, Result};
use calamine::{Data, Reader};
use rust_xlsxwriter::{Format, Workbook};
use std::path::Path;

pub type Row = Vec<Option<String>>;

pub fn is_spreadsheet(file: &Path) -> bool {
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    matches!(ext.as_str(), "xlsx" | "xlsm" | "xls" | "ods")
}

/// Número que Excel puede guardar sin perder ceros iniciales ni precisión.
fn safe_number(s: &str) -> Option<f64> {
    let body = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = body.split_once('.').map_or((body, None), |(i, f)| (i, Some(f)));
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let plain = digits(int) && (int.len() == 1 || !int.starts_with('0')) && frac.is_none_or(digits);
    (plain && int.len() + frac.map_or(0, str::len) <= 15).then(|| s.parse().ok()).flatten()
}

/// Escribe un .xlsx. Una columna es numérica solo si todos sus valores lo son.
pub fn write_xlsx(file: &Path, headers: &[&str], rows: &[Vec<Option<&str>>]) -> Result<()> {
    if rows.len() >= 1_048_576 || headers.len() > 16_384 {
        bail!(tr("Excel admite como máximo 1.048.575 filas y 16.384 columnas; exporte a CSV"));
    }
    let numeric: Vec<bool> = (0..headers.len())
        .map(|c| rows.iter().filter_map(|r| r[c]).all(|v| safe_number(v).is_some()))
        .collect();
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    let bold = Format::new().set_bold();
    for (c, name) in headers.iter().enumerate() {
        sheet.write_string_with_format(0, c as u16, *name, &bold)?;
    }
    sheet.set_freeze_panes(1, 0)?;
    for (r, row) in rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            let Some(value) = value else { continue };
            let (r, c16) = (r as u32 + 1, c as u16);
            match safe_number(value).filter(|_| numeric[c]) {
                Some(n) => sheet.write_number(r, c16, n)?,
                // Siempre como texto: un valor "=..." no se vuelve fórmula.
                None => sheet
                    .write_string(r, c16, *value)
                    .with_context(|| fill(tr("Fila {}, columna «{}»: no cabe en Excel"), &[&r, &headers[c]]))?,
            };
        }
    }
    book.save(file).with_context(|| fill(tr("No se pudo guardar {}"), &[&file.display()]))
}

pub fn sheet_names(file: &Path) -> Result<Vec<String>> {
    Ok(calamine::open_workbook_auto(file)?.sheet_names())
}

fn text(cell: &Data) -> Result<Option<String>> {
    Ok(match cell {
        Data::Empty => None,
        Data::String(s) => Some(s.clone()),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => Some((*f as i64).to_string()),
        Data::Float(f) => Some(f.to_string()),
        Data::Int(i) => Some(i.to_string()),
        Data::Bool(b) => Some(b.to_string()),
        Data::DateTime(d) => {
            let when = d.as_datetime().context(tr("Fecha no válida en la hoja"))?;
            // "AAAA-MM-DD HH:MM:SS"; se recorta según lo que tenga la celda.
            let full = when.to_string();
            let (date, time) = full.split_once(' ').unwrap_or((full.as_str(), ""));
            Some(if d.as_f64() < 1.0 {
                time.to_string()
            } else if d.as_f64().fract() == 0.0 {
                date.to_string()
            } else {
                full.clone()
            })
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => Some(s.clone()),
        Data::Error(e) => bail!("{}", fill(tr("La hoja tiene una celda con error: {}"), &[&e])),
    })
}

/// Primera fila como nombres de columna y el resto como datos; las celdas
/// vacías son NULL y las filas totalmente vacías se omiten.
pub fn read_sheet(file: &Path, sheet: &str) -> Result<(Vec<String>, Vec<Row>)> {
    let range = calamine::open_workbook_auto(file)?.worksheet_range(sheet)?;
    let mut lines = range.rows();
    let Some(first) = lines.next() else { bail!(tr("La hoja está vacía")) };
    let mut headers = Vec::new();
    for cell in first {
        headers.push(text(cell)?.unwrap_or_default().trim().to_string());
    }
    let mut rows = Vec::new();
    for line in lines {
        let row: Row = line.iter().map(text).collect::<Result<_>>()?;
        if row.iter().any(Option::is_some) {
            rows.push(row);
        }
    }
    // Columnas sobrantes a la derecha, sin nombre ni datos.
    while headers.last().is_some_and(String::is_empty) && rows.iter().all(|r| r[headers.len() - 1].is_none()) {
        headers.pop();
        rows.iter_mut().for_each(|r| r.truncate(headers.len()));
    }
    if headers.is_empty() || headers.iter().any(String::is_empty) {
        bail!(tr("La primera fila debe nombrar todas las columnas"));
    }
    Ok((headers, rows))
}

/// CSV que distingue NULL (vacío) de texto vacío (""), como espera COPY.
pub fn to_csv(headers: &[String], rows: &[Row]) -> String {
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = headers.iter().map(|h| quote(h)).collect::<Vec<_>>().join(",") + "\n";
    for row in rows {
        let cells: Vec<String> = row.iter().map(|v| v.as_deref().map(quote).unwrap_or_default()).collect();
        out += &(cells.join(",") + "\n");
    }
    out
}

/// `INSERT` por fila. `table` puede ser `tabla` o `esquema.tabla`.
pub fn to_inserts(table: &str, headers: &[&str], rows: &[Vec<Option<&str>>]) -> String {
    use super::sql;
    let table = match table.split_once('.') {
        Some((schema, name)) => sql::qualified(schema, name),
        None => sql::ident(table),
    };
    let columns: Vec<String> = headers.iter().map(|h| sql::ident(h)).collect();
    let columns = columns.join(", ");
    let mut out = String::new();
    for row in rows {
        let values: Vec<String> = row.iter().map(|v| v.map_or_else(|| "NULL".into(), sql::literal)).collect();
        out += &format!("INSERT INTO {table} ({columns}) VALUES ({});\n", values.join(", "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xlsx_round_trip_keeps_text_and_nulls() {
        let file = std::env::temp_dir().join(format!("pgmrt-{}.xlsx", std::process::id()));
        let rows = vec![
            vec![Some("12"), Some("007"), Some("=1+1")],
            vec![None, Some("12345678901234567890"), Some("año, \"x\"")],
        ];
        write_xlsx(&file, &["n", "codigo", "texto"], &rows).unwrap();
        let sheet = sheet_names(&file).unwrap().remove(0);
        let (headers, read) = read_sheet(&file, &sheet).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(headers, ["n", "codigo", "texto"]);
        let expected: Vec<Row> = rows.iter().map(|r| r.iter().map(|v| v.map(str::to_string)).collect()).collect();
        assert_eq!(read, expected);
        assert!(to_csv(&headers, &read).contains("\n,\"12345678901234567890\""));
    }
}
