//! Secuencias: lectura de sus propiedades y SQL para modificarlas.
use crate::i18n::{fill, tr};
use super::{db::describe, format, sql};
use anyhow::{bail, Context, Result};
use tokio_postgres::Client;

/// Las propiedades tal como se escriben en el formulario.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct SequenceProps {
    pub schema: String,
    pub name: String,
    pub data_type: String,
    /// Vacío si no se tiene permiso para leerlo.
    pub next: String,
    pub start: String,
    pub increment: String,
    pub min: String,
    pub max: String,
    pub cache: String,
    pub cycle: bool,
    /// `esquema.tabla.columna`, o vacío.
    pub owner: String,
    /// La creó una columna de identidad: su dueño no se puede cambiar.
    pub identity: bool,
    pub temporary: bool,
    pub comment: String,
}

pub async fn load(c: &Client, oid: u32) -> Result<SequenceProps> {
    let q = "SELECT n.nspname::text, c.relname::text, pg_catalog.format_type(s.seqtypid, NULL),
                    s.seqstart::text, s.seqincrement::text, s.seqmin::text, s.seqmax::text, s.seqcache::text,
                    s.seqcycle, c.relpersistence = 't', COALESCE(pg_catalog.obj_description(c.oid, 'pg_class'), '')
               FROM pg_catalog.pg_sequence s
               JOIN pg_catalog.pg_class c ON c.oid = s.seqrelid
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
              WHERE c.oid = $1";
    let r = c.query_opt(q, &[&oid]).await.map_err(describe)?.context(tr("La secuencia ya no existe"))?;
    let mut s = SequenceProps {
        schema: r.get(0),
        name: r.get(1),
        data_type: r.get(2),
        start: r.get(3),
        increment: r.get(4),
        min: r.get(5),
        max: r.get(6),
        cache: r.get(7),
        cycle: r.get(8),
        temporary: r.get(9),
        comment: r.get(10),
        ..Default::default()
    };
    let q = "SELECT n.nspname::text, t.relname::text, a.attname::text, d.deptype = 'i'
               FROM pg_catalog.pg_depend d
               JOIN pg_catalog.pg_class t ON t.oid = d.refobjid
               JOIN pg_catalog.pg_namespace n ON n.oid = t.relnamespace
               JOIN pg_catalog.pg_attribute a ON a.attrelid = t.oid AND a.attnum = d.refobjsubid
              WHERE d.objid = $1 AND d.classid = 'pg_catalog.pg_class'::regclass AND d.deptype IN ('a','i')";
    if let Some(r) = c.query_opt(q, &[&oid]).await.map_err(describe)? {
        s.owner = [0, 1, 2].map(|i| r.get::<_, String>(i)).join(".");
        s.identity = r.get(3);
    }
    let q = format!("SELECT last_value, is_called, {} FROM {}", "$1::int8", sql::qualified(&s.schema, &s.name));
    let step: i64 = s.increment.parse().unwrap_or(1);
    // Sin permiso de lectura sobre la secuencia se muestra lo demás.
    if let Ok(r) = c.query_one(&q, &[&step]).await {
        let (last, called): (i64, bool) = (r.get(0), r.get(1));
        s.next = if called { last.saturating_add(step) } else { last }.to_string();
    }
    Ok(s)
}

/// `esquema.tabla.columna` (o `tabla.columna`) entre comillas.
fn column(schema: &str, owner: &str) -> Result<String> {
    let parts: Vec<&str> = owner.trim().split('.').map(|p| p.trim().trim_matches('"')).collect();
    let (schema, table, column) = match parts[..] {
        [table, column] => (schema, table, column),
        [schema, table, column] => (schema, table, column),
        _ => bail!(tr("«Propiedad de» se escribe como esquema.tabla.columna")),
    };
    Ok(format!("{}.{}", sql::qualified(schema, table), sql::ident(column)))
}

impl SequenceProps {
    pub fn ddl(&self) -> String {
        let cycle = if self.cycle { "CYCLE" } else { "NO CYCLE" };
        let mut out = format!(
            "CREATE {}SEQUENCE {}\n  AS {}\n  INCREMENT BY {}\n  MINVALUE {}\n  MAXVALUE {}\n  START WITH {}\n  CACHE {}\n  {cycle}",
            if self.temporary { "TEMPORARY " } else { "" },
            sql::qualified(&self.schema, &self.name),
            format::type_name(&self.data_type),
            self.increment,
            self.min,
            self.max,
            self.start,
            self.cache,
        );
        if !self.owner.is_empty() && !self.identity {
            if let Ok(owner) = column(&self.schema, &self.owner) {
                out += &format!("\n  OWNED BY {owner}");
            }
        }
        out + ";"
    }

    /// Las sentencias que llevan de `before` a lo escrito.
    pub fn changes(&self, before: &Self) -> Result<Vec<String>> {
        let mut options = String::new();
        for (label, value, old, clause) in [
            (tr("Incremento"), &self.increment, &before.increment, "INCREMENT BY"),
            (tr("Valor mínimo"), &self.min, &before.min, "MINVALUE"),
            (tr("Valor máximo"), &self.max, &before.max, "MAXVALUE"),
            (tr("Valor inicial"), &self.start, &before.start, "START WITH"),
            (tr("Siguiente valor"), &self.next, &before.next, "RESTART WITH"),
            (tr("Caché"), &self.cache, &before.cache, "CACHE"),
        ] {
            if value.trim() != old {
                let number: i64 = value.trim().parse().with_context(|| fill(tr("{}: escriba un número entero"), &[&label]))?;
                options += &format!(" {clause} {number}");
            }
        }
        if self.cycle != before.cycle {
            options += if self.cycle { " CYCLE" } else { " NO CYCLE" };
        }
        if self.owner.trim() != before.owner && !before.identity {
            options += " OWNED BY ";
            options += &match self.owner.trim() {
                "" => "NONE".to_string(),
                owner => column(&before.schema, owner)?,
            };
        }
        let mut name = sql::qualified(&before.schema, &before.name);
        let mut out = Vec::new();
        if !options.is_empty() {
            out.push(format!("ALTER SEQUENCE {name}{options}"));
        }
        if self.comment != before.comment {
            let text = if self.comment.is_empty() { "NULL".into() } else { sql::literal(&self.comment) };
            out.push(format!("COMMENT ON SEQUENCE {name} IS {text}"));
        }
        let (schema, renamed) = (self.schema.trim(), self.name.trim());
        if schema.is_empty() || renamed.is_empty() {
            bail!(tr("El esquema y el nombre son obligatorios"));
        }
        if schema != before.schema {
            out.push(format!("ALTER SEQUENCE {name} SET SCHEMA {}", sql::ident(schema)));
            name = sql::qualified(schema, &before.name);
        }
        if renamed != before.name {
            out.push(format!("ALTER SEQUENCE {name} RENAME TO {}", sql::ident(renamed)));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_sent() {
        let before = SequenceProps {
            schema: "public".into(),
            name: "s".into(),
            next: "3".into(),
            start: "1".into(),
            increment: "1".into(),
            min: "1".into(),
            max: "10".into(),
            cache: "1".into(),
            owner: "public.t.id".into(),
            ..Default::default()
        };
        assert!(before.changes(&before).unwrap().is_empty());
        let after = SequenceProps { next: " 7 ".into(), cycle: true, owner: String::new(), name: "otra".into(), ..before.clone() };
        assert_eq!(
            after.changes(&before).unwrap(),
            [
                r#"ALTER SEQUENCE public.s RESTART WITH 7 CYCLE OWNED BY NONE"#,
                r#"ALTER SEQUENCE public.s RENAME TO otra"#
            ]
        );
        let bad = SequenceProps { max: "1; DROP TABLE t".into(), ..before.clone() };
        assert!(bad.changes(&before).is_err());
    }
}
