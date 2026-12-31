//! Qué hay detrás de un resultado: el tipo de cada columna y, si todas salen de
//! una tabla con clave primaria, lo necesario para editar sus filas.
use crate::i18n::{tr};
use super::{
    catalog::Column as Field,
    db::{self, Session},
    edit::{self, Changes, Row},
    sql,
};
use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;
use tokio_postgres::types::Type;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Text,
    Number,
    Bool,
}

#[derive(Debug, Default)]
pub struct Meta {
    pub kinds: Vec<Kind>,
    pub source: Option<Source>,
    /// Por qué no se puede editar.
    pub read_only: String,
}

/// La tabla de la que salen las columnas.
#[derive(Debug)]
pub struct Source {
    pub schema: String,
    pub table: String,
    /// Una por columna del resultado, con el nombre real en la tabla.
    pub fields: Vec<Field>,
    /// Columnas que se pueden escribir.
    pub editable: Vec<bool>,
}

fn kind_of(t: &Type) -> Kind {
    match *t {
        Type::BOOL => Kind::Bool,
        Type::INT2 | Type::INT4 | Type::INT8 | Type::FLOAT4 | Type::FLOAT8 | Type::NUMERIC | Type::OID | Type::MONEY => {
            Kind::Number
        }
        _ => Kind::Text,
    }
}

/// Veces que la tabla se nombra como origen. En una unión de la tabla consigo
/// misma no se sabría qué fila se edita.
fn mentions(statement: &str, table: &str) -> usize {
    sql::sources(statement).iter().filter(|s| s.name == table).count()
}

/// Ejecuta `f` sin estropear una transacción abierta si falla.
async fn guarded<T>(session: &Session, f: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    // Fuera de una transacción SAVEPOINT da error y no hace falta.
    let inside = session.run("SAVEPOINT pgmrt", 0).await.is_ok();
    let result = f.await;
    if inside {
        if result.is_err() {
            session.run("ROLLBACK TO SAVEPOINT pgmrt", 0).await?;
        }
        session.run("RELEASE SAVEPOINT pgmrt", 0).await?;
    }
    result
}

/// Tipos y origen de las columnas que devuelve una sentencia ya ejecutada.
pub async fn describe(session: &Session, statement: &str) -> Result<Meta> {
    let prepare = async { session.editor.prepare(statement).await.map_err(db::describe) };
    let prepared = guarded(session, prepare).await?;
    let columns = prepared.columns();
    let kinds = columns.iter().map(|c| kind_of(c.type_())).collect();
    let mut meta = Meta { kinds, ..Default::default() };

    let mut tables: Vec<u32> = columns.iter().filter_map(|c| c.table_oid()).collect();
    tables.sort_unstable();
    tables.dedup();
    let [oid] = tables[..] else {
        meta.read_only = if tables.is_empty() {
            tr("las columnas no salen directamente de una tabla").into()
        } else {
            tr("el resultado mezcla columnas de varias tablas").into()
        };
        return Ok(meta);
    };
    let q = "SELECT n.nspname::text, c.relname::text, c.relkind::text, a.attnum, a.attname::text,
                    a.attnotnull, pg_catalog.format_type(a.atttypid, a.atttypmod),
                    COALESCE(to_jsonb(a) ->> 'attgenerated', '') <> '' OR a.attidentity = 'a',
                    COALESCE(a.attnum = ANY (i.indkey), false)
               FROM pg_catalog.pg_class c
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
               JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped
               LEFT JOIN pg_catalog.pg_index i ON i.indrelid = c.oid AND i.indisprimary
              WHERE c.oid = $1";
    let rows = session.meta.query(q, &[&oid]).await.map_err(db::describe)?;
    let Some(first) = rows.first() else {
        meta.read_only = tr("la tabla no es visible fuera de esta transacción").into();
        return Ok(meta);
    };
    let (schema, table, relkind): (String, String, String) = (first.get(0), first.get(1), first.get(2));
    let attributes: BTreeMap<i16, &tokio_postgres::Row> = rows.iter().map(|r| (r.get(3), r)).collect();
    let keys: Vec<i16> = attributes.iter().filter(|a| a.1.get::<_, bool>(8)).map(|a| *a.0).collect();
    let numbers: Vec<Option<i16>> = columns.iter().map(|c| c.table_oid().and_then(|_| c.column_id())).collect();
    let problem = if !matches!(relkind.as_str(), "r" | "p" | "f") {
        tr("es una vista")
    } else if keys.is_empty() {
        tr("la tabla no tiene clave primaria")
    } else if !keys.iter().all(|k| numbers.contains(&Some(*k))) {
        tr("falta la clave primaria en el resultado")
    } else if mentions(statement, &table) > 1 {
        tr("la tabla aparece más de una vez en la consulta")
    } else {
        ""
    };
    if !problem.is_empty() {
        meta.read_only = problem.into();
        return Ok(meta);
    }
    let mut editable = Vec::new();
    let mut fields = Vec::new();
    for number in numbers {
        let found = number.and_then(|n| attributes.get(&n));
        // Las calculadas y las de identidad «siempre» las pone el servidor.
        editable.push(found.is_some_and(|r| !r.get::<_, bool>(7)));
        fields.push(Field {
            name: found.map_or_else(String::new, |r| r.get(4)),
            data_type: found.map_or_else(String::new, |r| crate::format::type_name(r.get(6))),
            not_null: found.is_some_and(|r| r.get(5)),
            default: None,
            primary_key: found.is_some_and(|r| r.get(8)),
            identity: false,
            generated: found.is_none(),
            unique: None,
            comment: None,
        });
    }
    meta.source = Some(Source { schema, table, fields, editable });
    Ok(meta)
}

/// Qué hacer con una fila.
#[derive(Debug, Clone)]
pub enum Edit {
    /// Columnas cambiadas y su valor nuevo.
    Update(usize, BTreeMap<usize, Option<String>>),
    /// Las columnas ausentes toman su valor por defecto.
    Insert(BTreeMap<usize, Option<String>>),
    Delete(usize),
    Reload(usize),
}

/// La sentencia para esa edición. Salvo al borrar, devuelve los valores que
/// quedaron en el servidor para las columnas de la tabla.
pub fn statement(source: &Source, rows: &[Row], edit: &Edit) -> Result<String> {
    let returning: Vec<String> =
        source.fields.iter().filter(|f| !f.name.is_empty()).map(|f| sql::ident(&f.name)).collect();
    let mut changes = Changes::default();
    let one = |row: &Row, changes: &Changes| -> Result<String> {
        let found = edit::statements(&source.schema, &source.table, &source.fields, std::slice::from_ref(row), changes)?;
        found.into_iter().next().context(tr("No hay cambios"))
    };
    let row = |i: usize| rows.get(i).context(tr("La fila ya no está en el resultado"));
    let text = match edit {
        Edit::Update(i, values) => {
            changes.updates.extend(values.iter().map(|(&c, v)| ((0, c), v.clone())));
            one(row(*i)?, &changes)? + " RETURNING " + &returning.join(", ")
        }
        Edit::Insert(values) => {
            changes.inserted.push((0..source.fields.len()).map(|c| values.get(&c).cloned()).collect());
            one(&Vec::new(), &changes)? + " RETURNING " + &returning.join(", ")
        }
        Edit::Delete(i) => {
            changes.deleted.insert(0);
            one(row(*i)?, &changes)?
        }
        Edit::Reload(i) => {
            let row = row(*i)?;
            let key: Vec<String> = source
                .fields
                .iter()
                .enumerate()
                .filter(|(_, f)| f.primary_key)
                .map(|(c, f)| {
                    let value = row[c].as_deref().map_or_else(|| "NULL".into(), sql::literal);
                    format!("{} = {value}", sql::ident(&f.name))
                })
                .collect();
            let name = sql::qualified(&source.schema, &source.table);
            format!("SELECT {} FROM {name} WHERE {}", returning.join(", "), key.join(" AND "))
        }
    };
    Ok(text)
}

/// Ejecuta la sentencia en la sesión de la pestaña, que debe afectar una fila.
/// Devuelve la fila resultante, o `None` al borrar.
pub async fn apply(session: &Session, sql: &str) -> Result<Option<Row>> {
    guarded(session, async {
        let mut sets = session.run(sql, 2).await?;
        let Some(set) = sets.pop().filter(|s| s.count == 1) else {
            bail!(tr("La fila cambió o ya no existe desde que se leyó; no se guardó nada. Vuelva a ejecutar la consulta."));
        };
        Ok(set.rows.into_iter().next())
    })
    .await
}

/// Coloca los valores devueltos en la fila del resultado.
pub fn merge(source: &Source, row: &mut Row, returned: Row) {
    let targets = source.fields.iter().enumerate().filter(|(_, f)| !f.name.is_empty());
    for ((column, _), value) in targets.zip(returned) {
        row[column] = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_self_joins() {
        assert_eq!(mentions("select doc.id from public.doc where doc.a = 1", "doc"), 1);
        assert_eq!(mentions("select a.id, b.x from doc a join \"doc\" b on 1=1", "doc"), 2);
    }
}

#[cfg(test)]
mod mention_tests {
    use super::mentions;

    #[test]
    fn a_column_named_like_its_table_is_not_a_second_mention() {
        assert_eq!(mentions("SELECT * FROM rut WHERE rut = '77291493-8'", "rut"), 1);
        assert_eq!(mentions("select idrut, rut from public.rut r where r.rut like '7%' order by rut", "rut"), 1);
        assert_eq!(mentions("select extract(year from rut) from rut", "rut"), 1);
        assert_eq!(mentions("select * from rut a, rut b", "rut"), 2);
        assert_eq!(mentions("select * from rut a join public.rut b on true", "rut"), 2);
    }
}
