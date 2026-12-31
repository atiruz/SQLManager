//! Consultas al catálogo del servidor y generación de SQL a partir de él.
use crate::i18n::{tr};
use super::{db::describe, depends, sequence::{self, SequenceProps}, format::{self, format as format_sql}, sql};
use anyhow::Result;
use tokio_postgres::Client;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum ObjectKind {
    Table,
    View,
    MaterializedView,
    ForeignTable,
    Sequence,
    Function,
    Type,
    Index,
    Trigger,
}

impl ObjectKind {
    pub const ALL: [Self; 9] = [
        Self::Table,
        Self::View,
        Self::MaterializedView,
        Self::ForeignTable,
        Self::Sequence,
        Self::Function,
        Self::Type,
        Self::Index,
        Self::Trigger,
    ];

    /// `relkind` de pg_class, más `F` para funciones y `T` para tipos.
    pub fn from_code(code: &str) -> Self {
        match code {
            "v" => Self::View,
            "m" => Self::MaterializedView,
            "f" => Self::ForeignTable,
            "S" => Self::Sequence,
            "F" => Self::Function,
            "T" => Self::Type,
            "i" | "I" => Self::Index,
            "G" => Self::Trigger,
            _ => Self::Table,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Table => tr("Tablas"),
            Self::View => tr("Vistas"),
            Self::MaterializedView => tr("Vistas materializadas"),
            Self::ForeignTable => tr("Tablas foráneas"),
            Self::Sequence => tr("Secuencias"),
            Self::Function => tr("Funciones"),
            Self::Type => tr("Tipos y dominios"),
            Self::Index => tr("Índices"),
            Self::Trigger => tr("Disparadores"),
        }
    }

    pub fn has_rows(self) -> bool {
        !matches!(self, Self::Sequence | Self::Function | Self::Type | Self::Index | Self::Trigger)
    }
}

/// Qué devuelve una función.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum Flavor {
    #[default]
    Value,
    /// `SETOF` o `TABLE`.
    Set,
    Procedure,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Object {
    pub schema: String,
    pub name: String,
    pub kind: ObjectKind,
    pub oid: u32,
    /// Solo se distingue al listar funciones.
    pub flavor: Flavor,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Column {
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub default: Option<String>,
    pub primary_key: bool,
    pub identity: bool,
    pub generated: bool,
    /// Índice único que no es la clave: `true` si cubre solo esta columna.
    pub unique: Option<bool>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    pub on_update: String,
    pub on_delete: String,
    pub deferrable: bool,
    pub initially_deferred: bool,
    pub comment: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TableIndex {
    pub name: String,
    /// Expresiones indexadas, si las hay.
    pub expression: Option<String>,
    pub columns: Vec<String>,
    pub method: String,
    pub unique: bool,
    pub primary: bool,
    /// Condición de un índice parcial.
    pub predicate: Option<String>,
    pub comment: Option<String>,
    pub deferrable: bool,
    pub initially_deferred: bool,
    pub definition: String,
}

#[derive(Debug, Clone)]
pub struct Details {
    pub object: Object,
    pub columns: Vec<Column>,
    pub foreign_keys: Vec<ForeignKey>,
    /// (nombre, definición)
    pub constraints: Vec<(String, String)>,
    pub indexes: Vec<TableIndex>,
    pub triggers: Vec<(String, String)>,
    pub dependencies: depends::Dependencies,
    pub ddl: String,
    /// Solo en las secuencias.
    pub sequence: Option<SequenceProps>,
}

/// Bases a las que el usuario puede conectarse, sin las plantillas.
pub async fn databases(c: &Client) -> Result<Vec<String>> {
    let rows = c
        .query(
            "SELECT datname::text FROM pg_catalog.pg_database
             WHERE datallowconn AND NOT datistemplate
               AND pg_catalog.has_database_privilege(datname, 'CONNECT') ORDER BY 1",
            &[],
        )
        .await
        .map_err(describe)?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

pub async fn schemas(c: &Client) -> Result<Vec<String>> {
    let rows = c
        .query(
            "SELECT nspname::text FROM pg_catalog.pg_namespace
             WHERE nspname !~ '^pg_(toast|temp)' ORDER BY nspname IN ('pg_catalog','information_schema'), 1",
            &[],
        )
        .await
        .map_err(describe)?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

pub async fn objects(c: &Client, schema: &str, version: i32) -> Result<Vec<Object>> {
    // pg_proc.prokind existe desde PostgreSQL 11.
    let not_aggregate = if version >= 110_000 { "p.prokind IN ('f','p')" } else { "NOT p.proisagg AND NOT p.proiswindow" };
    let procedure = if version >= 110_000 { "p.prokind = 'p'" } else { "false" };
    let q = format!(
        "SELECT c.relname::text, c.relkind::text, c.oid, ''::text FROM pg_catalog.pg_class c
           JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
          WHERE n.nspname = $1::text AND c.relkind IN ('r','p','v','m','f','S','i','I')
         UNION ALL
         SELECT g.tgname::text, 'G', g.oid, '' FROM pg_catalog.pg_trigger g
           JOIN pg_catalog.pg_class r ON r.oid = g.tgrelid JOIN pg_catalog.pg_namespace n ON n.oid = r.relnamespace
          WHERE n.nspname = $1::text AND NOT g.tgisinternal
         UNION ALL
         SELECT p.proname || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')', 'F', p.oid,
                CASE WHEN {procedure} THEN 'p' WHEN p.proretset THEN 's' ELSE '' END
           FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
          WHERE n.nspname = $1::text AND {not_aggregate}
         UNION ALL
         SELECT t.typname::text, 'T', t.oid, '' FROM pg_catalog.pg_type t
           JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace
          WHERE n.nspname = $1::text AND (t.typtype IN ('e','d','r') OR t.typtype = 'c' AND EXISTS
                (SELECT 1 FROM pg_catalog.pg_class r WHERE r.oid = t.typrelid AND r.relkind = 'c'))
         ORDER BY 1"
    );
    let rows = c.query(&q, &[&schema]).await.map_err(describe)?;
    Ok(rows
        .iter()
        .map(|r| Object {
            schema: schema.to_string(),
            name: r.get(0),
            kind: ObjectKind::from_code(&r.get::<_, String>(1)),
            oid: r.get(2),
            flavor: match r.get::<_, String>(3).as_str() {
                "s" => Flavor::Set,
                "p" => Flavor::Procedure,
                _ => Flavor::Value,
            },
        })
        .collect())
}

pub async fn details(c: &Client, object: Object, version: i32) -> Result<Details> {
    let mut object = object;
    let oid = object.oid;
    // La tabla pudo cambiar de nombre desde que se listó.
    if object.kind.has_rows() || matches!(object.kind, ObjectKind::Sequence | ObjectKind::Index) {
        let q = "SELECT n.nspname::text, c.relname::text FROM pg_catalog.pg_class c
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace WHERE c.oid = $1";
        let Some(r) = c.query_opt(q, &[&oid]).await.map_err(describe)? else {
            anyhow::bail!(tr("El objeto ya no existe"));
        };
        (object.schema, object.name) = (r.get(0), r.get(1));
    }
    let (mut columns, mut foreign_keys) = (Vec::new(), Vec::new());
    if object.kind.has_rows() {
        let generated = if version >= 120_000 { "a.attgenerated <> ''" } else { "false" };
        let q = format!(
            "SELECT a.attname::text, pg_catalog.format_type(a.atttypid, a.atttypmod), a.attnotnull,
                    pg_catalog.pg_get_expr(d.adbin, d.adrelid),
                    COALESCE(a.attnum = ANY(i.indkey), false), a.attidentity::text, {generated},
                    (SELECT bool_or(u.indnatts = 1) FROM pg_catalog.pg_index u
                      WHERE u.indrelid = a.attrelid AND u.indisunique AND NOT u.indisprimary AND a.attnum = ANY(u.indkey)),
                    pg_catalog.col_description(a.attrelid, a.attnum)
               FROM pg_catalog.pg_attribute a
               LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
               LEFT JOIN pg_catalog.pg_index i ON i.indrelid = a.attrelid AND i.indisprimary
              WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"
        );
        for r in c.query(&q, &[&oid]).await.map_err(describe)? {
            let identity: String = r.get(5);
            columns.push(Column {
                name: r.get(0),
                data_type: format::type_name(&r.get::<_, String>(1)),
                not_null: r.get(2),
                default: r.get(3),
                primary_key: r.get(4),
                identity: identity == "a",
                generated: r.get(6),
                unique: r.get(7),
                comment: r.get(8),
            });
        }
        let q = "SELECT con.conname::text, n.nspname::text, t.relname::text,
                   ARRAY(SELECT a.attname::text FROM unnest(con.conkey) WITH ORDINALITY k(num, ord)
                         JOIN pg_catalog.pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.num ORDER BY ord),
                   ARRAY(SELECT a.attname::text FROM unnest(con.confkey) WITH ORDINALITY k(num, ord)
                         JOIN pg_catalog.pg_attribute a ON a.attrelid = con.confrelid AND a.attnum = k.num ORDER BY ord),
                   con.confupdtype::text, con.confdeltype::text, con.condeferrable, con.condeferred,
                   pg_catalog.obj_description(con.oid, 'pg_constraint')
              FROM pg_catalog.pg_constraint con
              JOIN pg_catalog.pg_class t ON t.oid = con.confrelid
              JOIN pg_catalog.pg_namespace n ON n.oid = t.relnamespace
             WHERE con.conrelid = $1 AND con.contype = 'f' ORDER BY 1";
        for r in c.query(q, &[&oid]).await.map_err(describe)? {
            foreign_keys.push(ForeignKey {
                name: r.get(0),
                ref_schema: r.get(1),
                ref_table: r.get(2),
                columns: r.get(3),
                ref_columns: r.get(4),
                on_update: action(&r.get::<_, String>(5)),
                on_delete: action(&r.get::<_, String>(6)),
                deferrable: r.get(7),
                initially_deferred: r.get(8),
                comment: r.get(9),
            });
        }
    }
    let (mut constraints, mut indexes, mut triggers) = (Vec::new(), Vec::new(), Vec::new());
    if object.kind.has_rows() {
        constraints = pairs(c, "SELECT conname::text, pg_catalog.pg_get_constraintdef(oid, true)
            FROM pg_catalog.pg_constraint WHERE conrelid = $1 AND contype IN ('p','u','f','c','x')
            ORDER BY contype <> 'p', conname", oid).await?;
        indexes = table_indexes(c, oid).await?;
        triggers = pairs(c, "SELECT tgname::text, pg_catalog.pg_get_triggerdef(oid, true)
            FROM pg_catalog.pg_trigger WHERE tgrelid = $1 AND NOT tgisinternal ORDER BY 1", oid).await?;
    }
    let sequence = match object.kind {
        ObjectKind::Sequence => Some(sequence::load(c, oid).await?),
        _ => None,
    };
    let ddl = match &sequence {
        Some(s) => s.ddl(),
        None => ddl(c, &object, &columns).await?,
    };
    let dependencies = depends::load(c, &object).await?;
    Ok(Details { object, columns, foreign_keys, constraints, indexes, triggers, dependencies, ddl, sequence })
}

fn action(code: &str) -> String {
    match code {
        "r" => "RESTRICT",
        "c" => "CASCADE",
        "n" => "SET NULL",
        "d" => "SET DEFAULT",
        _ => "NO ACTION",
    }
    .into()
}

async fn table_indexes(c: &Client, oid: u32) -> Result<Vec<TableIndex>> {
    let q = "SELECT i.relname::text,
            (SELECT string_agg(pg_catalog.pg_get_indexdef(x.indexrelid, n, true), ', ' ORDER BY n)
               FROM generate_series(1, x.indnatts::int) n WHERE x.indkey[n - 1] = 0),
            ARRAY(SELECT a.attname::text FROM generate_series(1, x.indnatts::int) n
                    JOIN pg_catalog.pg_attribute a ON a.attrelid = x.indrelid AND a.attnum = x.indkey[n - 1] ORDER BY n),
            m.amname::text, x.indisunique, x.indisprimary, pg_catalog.pg_get_expr(x.indpred, x.indrelid),
            pg_catalog.obj_description(i.oid, 'pg_class'), COALESCE(k.condeferrable, false),
            COALESCE(k.condeferred, false), pg_catalog.pg_get_indexdef(x.indexrelid)
       FROM pg_catalog.pg_index x
       JOIN pg_catalog.pg_class i ON i.oid = x.indexrelid
       JOIN pg_catalog.pg_am m ON m.oid = i.relam
       LEFT JOIN pg_catalog.pg_constraint k ON k.conindid = x.indexrelid AND k.conrelid = x.indrelid
                 AND k.contype IN ('p','u','x')
      WHERE x.indrelid = $1 ORDER BY 1";
    let rows = c.query(q, &[&oid]).await.map_err(describe)?;
    Ok(rows
        .iter()
        .map(|r| TableIndex {
            name: r.get(0),
            expression: r.get(1),
            columns: r.get(2),
            method: r.get(3),
            unique: r.get(4),
            primary: r.get(5),
            predicate: r.get(6),
            comment: r.get(7),
            deferrable: r.get(8),
            initially_deferred: r.get(9),
            definition: r.get(10),
        })
        .collect())
}

async fn pairs(c: &Client, q: &str, oid: u32) -> Result<Vec<(String, String)>> {
    Ok(c.query(q, &[&oid]).await.map_err(describe)?.iter().map(|r| (r.get(0), r.get(1))).collect())
}

async fn one_text(c: &Client, q: &str, oid: u32) -> Result<String> {
    Ok(c.query_one(q, &[&oid]).await.map_err(describe)?.get(0))
}

async fn ddl(c: &Client, o: &Object, columns: &[Column]) -> Result<String> {
    let name = sql::qualified(&o.schema, &o.name);
    Ok(match o.kind {
        ObjectKind::Function => routine_ddl(&one_text(c, "SELECT pg_catalog.pg_get_functiondef($1::oid)", o.oid).await?),
        ObjectKind::View | ObjectKind::MaterializedView => {
            let body = one_text(c, "SELECT pg_catalog.pg_get_viewdef($1::oid, true)", o.oid).await?;
            let head = if o.kind == ObjectKind::View { "CREATE OR REPLACE VIEW" } else { "CREATE MATERIALIZED VIEW" };
            // Igual que las consultas. El cuerpo de las funciones no se toca.
            format::types(&format_sql(&format!("{head} {name} AS\n{body}")))
        }
        ObjectKind::Sequence => format!("CREATE SEQUENCE {name};"),
        ObjectKind::Index => one_text(c, "SELECT pg_catalog.pg_get_indexdef($1::oid)", o.oid).await? + ";",
        ObjectKind::Trigger => {
            one_text(c, "SELECT pg_catalog.pg_get_triggerdef(oid, true) FROM pg_catalog.pg_trigger WHERE oid = $1", o.oid)
                .await?
                + ";"
        }
        ObjectKind::Type => {
            let q = "SELECT CASE t.typtype
                  WHEN 'e' THEN 'ENUM (' || (SELECT string_agg(pg_catalog.quote_literal(enumlabel), ', '
                                 ORDER BY enumsortorder) FROM pg_catalog.pg_enum WHERE enumtypid = t.oid) || ')'
                  WHEN 'd' THEN E'\\x01' || pg_catalog.format_type(t.typbasetype, t.typtypmod) || E'\\x02'
                       || COALESCE(' DEFAULT ' || t.typdefault, '') || CASE WHEN t.typnotnull THEN ' NOT NULL' ELSE '' END
                       || COALESCE((SELECT string_agg(' CONSTRAINT ' || pg_catalog.quote_ident(conname) || ' '
                                    || pg_catalog.pg_get_constraintdef(oid), '') FROM pg_catalog.pg_constraint
                                     WHERE contypid = t.oid AND contype = 'c'), '')
                  WHEN 'r' THEN E'RANGE (SUBTYPE = \\x01' || (SELECT pg_catalog.format_type(rngsubtype, NULL) || E'\\x02'
                                 FROM pg_catalog.pg_range WHERE rngtypid = t.oid) || ')'
                  ELSE E'(\\n  ' || COALESCE((SELECT string_agg(pg_catalog.quote_ident(attname) || ' '
                                    || E'\\x01' || pg_catalog.format_type(atttypid, atttypmod) || E'\\x02', E'\\n  ,' ORDER BY attnum)
                                    FROM pg_catalog.pg_attribute
                                   WHERE attrelid = t.typrelid AND attnum > 0 AND NOT attisdropped), '') || E'\\n)'
                  END, t.typtype = 'd'
                FROM pg_catalog.pg_type t WHERE t.oid = $1";
            let row = c.query_one(q, &[&o.oid]).await.map_err(describe)?;
            let (body, domain): (String, bool) = (row.get(0), row.get(1));
            let head = if domain { "CREATE DOMAIN" } else { "CREATE TYPE" };
            format::types(&format!("{head} {name} AS {};", marked_types(&body)))
        }
        ObjectKind::Table | ObjectKind::ForeignTable => {
            // Secuencias que pertenecen a una columna, como las escribe `pg_get_expr`.
            let q = "SELECT a.attname::text, d.objid::pg_catalog.regclass::text FROM pg_catalog.pg_depend d
                       JOIN pg_catalog.pg_class s ON s.oid = d.objid AND s.relkind = 'S'
                       JOIN pg_catalog.pg_attribute a ON a.attrelid = d.refobjid AND a.attnum = d.refobjsubid
                      WHERE d.classid = 'pg_catalog.pg_class'::pg_catalog.regclass
                        AND d.refclassid = 'pg_catalog.pg_class'::pg_catalog.regclass
                        AND d.refobjid = $1 AND d.deptype = 'a'";
            let owned = pairs(c, q, o.oid).await?;
            let mut lines: Vec<String> = columns
                .iter()
                .map(|col| {
                    let serial = serial_type(&o.name, col, &owned);
                    let mut l = format!("{} {}", sql::ident(&col.name), serial.unwrap_or(&col.data_type));
                    match col.default.as_ref().filter(|_| serial.is_none()) {
                        Some(d) if col.generated => l += &format!(" GENERATED ALWAYS AS ({d}) STORED"),
                        Some(d) => l += &format!(" DEFAULT {d}"),
                        None => {}
                    }
                    if col.identity {
                        l += " GENERATED ALWAYS AS IDENTITY";
                    }
                    if col.not_null {
                        l += " NOT NULL";
                    }
                    l
                })
                .collect();
            let q = "SELECT conname::text, pg_catalog.pg_get_constraintdef(oid, true)
                       FROM pg_catalog.pg_constraint WHERE conrelid = $1 AND contype IN ('p','u','f','c','x')
                      ORDER BY contype <> 'p', conname";
            for r in c.query(q, &[&o.oid]).await.map_err(describe)? {
                lines.push(format!("CONSTRAINT {} {}", sql::ident(r.get(0)), r.get::<_, String>(1)));
            }
            let mut out = format!(
                "-- DDL orientativo; para una copia exacta use pg_dump.\nCREATE TABLE {name} (\n  {}\n);",
                // Comas al principio, como en las consultas.
                lines.join("\n  ,")
            );
            let q = "SELECT pg_catalog.pg_get_indexdef(i.indexrelid) FROM pg_catalog.pg_index i
                      WHERE i.indrelid = $1 AND NOT EXISTS
                        (SELECT 1 FROM pg_catalog.pg_constraint k WHERE k.conindid = i.indexrelid)";
            for r in c.query(q, &[&o.oid]).await.map_err(describe)? {
                out += &format!("\n\n{};", r.get::<_, String>(0));
            }
            format::types(&out)
        }
    })
}

/// `SERIAL` y compañía, si la columna toma sus valores de su propia secuencia:
/// la que le pertenece o la que se llama `tabla_columna_seq`.
fn serial_type(table: &str, column: &Column, owned: &[(String, String)]) -> Option<&'static str> {
    let kind = match column.data_type.as_str() {
        "INTEGER" => "SERIAL",
        "BIGINT" => "BIGSERIAL",
        "SMALLINT" => "SMALLSERIAL",
        _ => return None,
    };
    let sequence = column.default.as_deref()?.strip_prefix("nextval('")?.strip_suffix("'::regclass)")?;
    let name = sequence.rsplit('.').next().unwrap_or(sequence).trim_matches('"');
    let own = owned.iter().any(|(c, s)| *c == column.name && s == sequence);
    (own || name == format!("{table}_{}_seq", column.name)).then_some(kind)
}

/// La definición de una función tal como se muestra y se edita.
pub fn routine_ddl(definition: &str) -> String {
    format_sql(&format!("{};", definition.trim_end()))
}

/// Escribe bien los nombres de tipo que la consulta marcó entre \x01 y \x02.
fn marked_types(body: &str) -> String {
    let mut parts = body.split('\u{1}');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let (name, rest) = part.split_once('\u{2}').unwrap_or((part, ""));
        out += &format::type_name(name);
        out += rest;
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Select,
    Insert,
    Update,
    Delete,
}

#[derive(Debug, Clone, Default)]
pub struct SelectSpec {
    /// Índices de columna elegidos; vacío = todas.
    pub columns: Vec<usize>,
    /// Índices de claves foráneas a unir con LEFT JOIN.
    pub joins: Vec<usize>,
    pub filter: String,
    pub order_by: Option<usize>,
    pub descending: bool,
    pub limit: Option<u32>,
}

impl Details {
    pub fn select(&self, spec: &SelectSpec) -> String {
        let alias = if spec.joins.is_empty() { "" } else { "t." };
        let mut cols: Vec<String> = self
            .columns
            .iter()
            .enumerate()
            .filter(|(i, _)| spec.columns.is_empty() || spec.columns.contains(i))
            .map(|(_, c)| format!("{alias}{}", sql::ident(&c.name)))
            .collect();
        let mut joins = String::new();
        for (n, fk) in spec.joins.iter().filter_map(|&i| self.foreign_keys.get(i)).enumerate() {
            let j = format!("j{}", n + 1);
            cols.push(format!("{j}.*"));
            let on: Vec<String> = fk
                .columns
                .iter()
                .zip(&fk.ref_columns)
                .map(|(a, b)| format!("{j}.{} = t.{}", sql::ident(b), sql::ident(a)))
                .collect();
            joins += &format!("\nLEFT JOIN {} {j} ON {}", sql::qualified(&fk.ref_schema, &fk.ref_table), on.join(" AND "));
        }
        let cols = if cols.is_empty() { "*".to_string() } else { cols.join(",\n       ") };
        let from = sql::qualified(&self.object.schema, &self.object.name);
        let mut q = format!("SELECT {cols}\nFROM {from}{}{joins}", if alias.is_empty() { "" } else { " t" });
        if !spec.filter.trim().is_empty() {
            q += &format!("\nWHERE {}", spec.filter.trim());
        }
        if let Some(c) = spec.order_by.and_then(|i| self.columns.get(i)) {
            q += &format!("\nORDER BY {alias}{}{}", sql::ident(&c.name), if spec.descending { " DESC" } else { "" });
        }
        if let Some(n) = spec.limit {
            q += &format!("\nLIMIT {n}");
        }
        q + ";"
    }

    /// Plantillas con marcadores `:nombre` que el usuario debe sustituir.
    pub fn template(&self, t: Template) -> String {
        let name = sql::qualified(&self.object.schema, &self.object.name);
        let writable: Vec<&Column> = self.columns.iter().filter(|c| !c.identity && !c.generated).collect();
        let pair = |c: &Column| format!("{} = :{}", sql::ident(&c.name), c.name);
        let mut key: Vec<String> = self.columns.iter().filter(|c| c.primary_key).map(pair).collect();
        if key.is_empty() {
            key.push(":condicion".into());
        }
        let key = key.join(" AND ");
        match t {
            Template::Select => self.select(&SelectSpec { limit: Some(100), ..Default::default() }),
            Template::Insert => format!(
                "INSERT INTO {name} ({})\nVALUES ({});",
                writable.iter().map(|c| sql::ident(&c.name)).collect::<Vec<_>>().join(", "),
                writable.iter().map(|c| format!(":{}", c.name)).collect::<Vec<_>>().join(", "),
            ),
            Template::Update => format!(
                "UPDATE {name}\nSET {}\nWHERE {key};",
                writable.iter().filter(|c| !c.primary_key).map(|c| pair(c)).collect::<Vec<_>>().join(",\n    "),
            ),
            Template::Delete => format!("DELETE FROM {name}\nWHERE {key};"),
        }
    }
}

#[cfg(test)]
mod serial_tests {
    use super::*;

    #[test]
    fn own_sequence_becomes_serial() {
        let column = |data_type: &str, default: &str| Column {
            name: "idproceso".into(),
            data_type: data_type.into(),
            not_null: true,
            default: Some(default.into()),
            primary_key: true,
            identity: false,
            generated: false,
            unique: None,
            comment: None,
        };
        let usual = "nextval('proceso_idproceso_seq'::regclass)";
        assert_eq!(serial_type("proceso", &column("INTEGER", usual), &[]), Some("SERIAL"));
        assert_eq!(serial_type("proceso", &column("BIGINT", usual), &[]), Some("BIGSERIAL"));
        assert_eq!(serial_type("proceso", &column("VARCHAR", usual), &[]), None);
        // Una secuencia compartida no es SERIAL, salvo que sea de la columna.
        let other = column("INTEGER", "nextval('global_seq'::regclass)");
        assert_eq!(serial_type("proceso", &other, &[]), None);
        let owned = [("idproceso".to_string(), "global_seq".to_string())];
        assert_eq!(serial_type("proceso", &other, &owned), Some("SERIAL"));
    }
}
