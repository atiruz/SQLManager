//! Edición de filas: genera el SQL de los cambios hechos en la rejilla.
use crate::i18n::{tr};
use super::{catalog::Column, db, sql};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet};

pub type Row = Vec<Option<String>>;

#[derive(Debug, Default, Clone)]
pub struct Changes {
    /// (fila, columna) -> valor nuevo; `None` es NULL.
    pub updates: BTreeMap<(usize, usize), Option<String>>,
    pub deleted: BTreeSet<usize>,
    /// Filas nuevas; una celda `None` usa el valor por defecto.
    pub inserted: Vec<Vec<Option<Option<String>>>>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.updates.is_empty() && self.deleted.is_empty() && self.inserted.is_empty()
    }
}

fn value(v: &Option<String>) -> String {
    v.as_deref().map_or_else(|| "NULL".into(), sql::literal)
}

/// Consulta de una página, ordenada por la clave para que sea estable.
pub fn page_query(schema: &str, table: &str, columns: &[Column], filter: &str, limit: u32, offset: u64) -> Result<String> {
    let names: Vec<String> = columns.iter().map(|c| sql::ident(&c.name)).collect();
    let mut q = format!("SELECT {} FROM {}", names.join(", "), sql::qualified(schema, table));
    if !filter.trim().is_empty() {
        q += &format!(" WHERE ({}\n)", filter.trim());
    }
    let key: Vec<String> = columns.iter().filter(|c| c.primary_key).map(|c| sql::ident(&c.name)).collect();
    if !key.is_empty() {
        q += &format!(" ORDER BY {}", key.join(", "));
    }
    q += &format!(" LIMIT {limit} OFFSET {offset}");
    if sql::statements(&q).len() != 1 {
        bail!(tr("El filtro debe ser una sola condición"));
    }
    Ok(q)
}

/// Una sentencia por fila afectada. Los UPDATE comprueban además que el valor
/// original no haya cambiado desde que se leyó.
pub fn statements(schema: &str, table: &str, columns: &[Column], rows: &[Row], changes: &Changes) -> Result<Vec<String>> {
    let name = sql::qualified(schema, table);
    let key: Vec<usize> = (0..columns.len()).filter(|&i| columns[i].primary_key).collect();
    let condition = |row: usize| -> Result<Vec<String>> {
        if key.is_empty() {
            bail!(tr("La tabla no tiene clave primaria: no se puede identificar la fila"));
        }
        Ok(key.iter().map(|&c| format!("{} = {}", sql::ident(&columns[c].name), value(&rows[row][c]))).collect())
    };
    let mut out = Vec::new();
    for &row in &changes.deleted {
        out.push(format!("DELETE FROM {name} WHERE {}", condition(row)?.join(" AND ")));
    }
    let mut updated: BTreeMap<usize, Vec<(usize, &Option<String>)>> = BTreeMap::new();
    for (&(row, column), new) in &changes.updates {
        if !changes.deleted.contains(&row) {
            updated.entry(row).or_default().push((column, new));
        }
    }
    for (row, cells) in updated {
        let mut set = Vec::new();
        let mut filter = condition(row)?;
        for (c, new) in cells {
            let column = sql::ident(&columns[c].name);
            set.push(format!("{column} = {}", value(new)));
            // format('%s') da el mismo texto que se leyó, para cualquier tipo.
            filter.push(match &rows[row][c] {
                Some(old) => format!("format('%s', {column}) = {}", sql::literal(old)),
                None => format!("{column} IS NULL"),
            });
        }
        out.push(format!("UPDATE {name} SET {} WHERE {}", set.join(", "), filter.join(" AND ")));
    }
    for new in &changes.inserted {
        let (names, values): (Vec<String>, Vec<String>) = new
            .iter()
            .enumerate()
            .filter_map(|(c, v)| v.as_ref().map(|v| (sql::ident(&columns[c].name), value(v))))
            .unzip();
        out.push(if names.is_empty() {
            format!("INSERT INTO {name} DEFAULT VALUES")
        } else {
            format!("INSERT INTO {name} ({}) VALUES ({})", names.join(", "), values.join(", "))
        });
    }
    Ok(out)
}

/// Ejecuta las sentencias en una conexión aparte. Con `transactional` es todo
/// o nada; con `one_row`, además, cada sentencia debe afectar exactamente una fila.
pub async fn apply(session: &db::Session, statements: &[String], transactional: bool, one_row: bool) -> Result<()> {
    let client = session.extra_connection().await?;
    if transactional {
        db::run(&client, "BEGIN", 0).await?;
    }
    for s in statements {
        // Al soltar la conexión sin COMMIT el servidor revierte todo.
        let result = db::run(&client, s, 0).await?;
        if one_row && result.iter().map(|r| r.count).sum::<u64>() != 1 {
            bail!(tr("Una fila cambió o ya no existe desde que se leyó; no se guardó nada. Recargue los datos."));
        }
    }
    if transactional {
        db::run(&client, "COMMIT", 0).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, primary_key: bool) -> Column {
        Column {
            name: name.into(),
            data_type: "text".into(),
            not_null: false,
            default: None,
            primary_key,
            identity: false,
            generated: false,
            unique: None,
            comment: None,
        }
    }

    #[test]
    fn builds_safe_statements() {
        let columns = [column("id", true), column("nombre", false)];
        let rows = vec![vec![Some("1".into()), Some("O'Brien".into())], vec![Some("2".into()), None]];
        let mut c = Changes::default();
        c.updates.insert((0, 1), None);
        c.deleted.insert(1);
        c.inserted.push(vec![None, Some(Some("x".into()))]);
        let s = statements("public", "t", &columns, &rows, &c).unwrap();
        assert_eq!(s[0], r#"DELETE FROM public.t WHERE id = '2'"#);
        assert!(s[1].contains(r#"SET nombre = NULL"#) && s[1].contains("'O''Brien'"), "{}", s[1]);
        assert_eq!(s[2], r#"INSERT INTO public.t (nombre) VALUES ('x')"#);
        assert!(statements("public", "t", &[column("id", false), column("n", false)], &rows, &c).is_err());
        assert!(page_query("s", "t", &columns, "true; DELETE FROM t", 10, 0).is_err());
    }
}
