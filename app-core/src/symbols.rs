//! Nombres de la base reconocidos dentro del texto de una consulta.
use super::{
    catalog::{Object, ObjectKind},
    db::describe,
    sql::{self, Kind},
};
use anyhow::Result;
use std::{collections::HashMap, ops::Range};
use tokio_postgres::Client;

#[derive(Debug, Clone, PartialEq)]
pub struct ColumnInfo {
    pub name: String,
    pub data_type: String,
    /// `[P]` clave primaria, `[U]` única, o vacío.
    pub mark: &'static str,
}

#[derive(Debug, Default)]
pub struct Index {
    /// El objeto y si se puede nombrar sin esquema (está en el `search_path`).
    list: Vec<(Object, bool)>,
    by_name: HashMap<String, Vec<usize>>,
    /// oid de la tabla o vista -> columnas en su orden
    columns: HashMap<u32, Vec<ColumnInfo>>,
}

pub struct Reference<'a> {
    /// Posición en bytes dentro del texto.
    pub range: Range<usize>,
    pub object: &'a Object,
}

impl Index {
    pub fn new(list: Vec<(Object, bool)>) -> Self {
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, (o, _)) in list.iter().enumerate() {
            // En las funciones el nombre trae los argumentos.
            let name = match o.kind {
                ObjectKind::Function => o.name.split('(').next().unwrap_or(&o.name),
                _ => &o.name,
            };
            by_name.entry(name.to_string()).or_default().push(i);
        }
        Self { list, by_name, columns: HashMap::new() }
    }

    pub fn with_columns(mut self, columns: HashMap<u32, Vec<ColumnInfo>>) -> Self {
        self.columns = columns;
        self
    }

    pub fn columns(&self, oid: u32) -> &[ColumnInfo] {
        self.columns.get(&oid).map_or(&[], Vec::as_slice)
    }

    fn find(&self, schema: Option<&str>, name: &str, call: bool) -> Option<&Object> {
        let found = self.by_name.get(name)?.iter().map(|&i| &self.list[i]);
        let mut found = found.filter(|(o, visible)| schema.map_or(*visible, |s| o.schema == s));
        let is_function = |o: &Object| o.kind == ObjectKind::Function;
        let first = found.clone().find(|(o, _)| is_function(o) == call);
        // Tras un nombre de tabla también puede ir un paréntesis: INSERT INTO t (...).
        first.or_else(|| found.find(|(o, _)| !is_function(o))).map(|(o, _)| o)
    }

    /// Todos los objetos, con si se pueden nombrar sin esquema.
    pub fn objects(&self) -> impl Iterator<Item = (&Object, bool)> {
        self.list.iter().map(|(o, visible)| (o, *visible))
    }

    /// Tabla o vista por nombre exacto.
    pub fn table(&self, schema: &str, name: &str) -> Option<&Object> {
        self.find(Some(schema), name, false)
    }

    pub fn references(&self, text: &str) -> Vec<Reference<'_>> {
        if self.list.is_empty() {
            return Vec::new();
        }
        let mut offset = 0;
        let tokens: Vec<(Kind, &str, usize)> = sql::tokens(text)
            .into_iter()
            .map(|(kind, part)| {
                offset += part.len();
                (kind, part, offset - part.len())
            })
            .collect();
        // Tras un punto, una palabra reservada también es un nombre.
        let name_at = |i: usize, qualified: bool| -> Option<String> {
            let &(kind, part, _) = tokens.get(i)?;
            match kind {
                Kind::Word => Some(part.to_lowercase()),
                Kind::Keyword if qualified => Some(part.to_lowercase()),
                Kind::Ident if part.len() > 1 => Some(part[1..part.len() - 1].replace("\"\"", "\"")),
                _ => None,
            }
        };
        let end = |i: usize| tokens[i].2 + tokens[i].1.len();
        let called = |i: usize| {
            tokens[i + 1..].iter().find(|t| !matches!(t.0, Kind::Space | Kind::Comment)).is_some_and(|t| t.1 == "(")
        };
        let mut out = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            let Some(first) = name_at(i, false) else {
                i += 1;
                continue;
            };
            let dot = tokens.get(i + 1).is_some_and(|t| t.1 == ".");
            let second = if dot { name_at(i + 2, true) } else { None };
            let qualified = second.and_then(|n| self.find(Some(&first), &n, called(i + 2)));
            let (object, last) = match qualified {
                Some(o) => (Some(o), i + 2),
                None => (self.find(None, &first, called(i)), i),
            };
            if let Some(object) = object {
                out.push(Reference { range: tokens[i].2..end(last), object });
            }
            // Lo que sigue a un punto es columna u otro calificador: no se repite.
            i = last + 1;
            while tokens.get(i).is_some_and(|t| t.1 == ".") {
                i += 2;
            }
        }
        out
    }
}

/// Objetos de usuario. `version` es `server_version_num`.
pub async fn load(c: &Client, version: i32) -> Result<Index> {
    let not_aggregate = if version >= 110_000 { "p.prokind IN ('f','p')" } else { "NOT p.proisagg AND NOT p.proiswindow" };
    let q = format!(
        "SELECT n.nspname::text, c.relname::text, c.relkind::text, c.oid, pg_catalog.pg_table_is_visible(c.oid)
           FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
          WHERE c.relkind IN ('r','p','v','m','f','S') AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
         UNION ALL
         SELECT n.nspname::text, p.proname || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')', 'F',
                p.oid, pg_catalog.pg_function_is_visible(p.oid)
           FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
          WHERE {not_aggregate} AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
         UNION ALL
         SELECT n.nspname::text, t.typname::text, 'T', t.oid, pg_catalog.pg_type_is_visible(t.oid)
           FROM pg_catalog.pg_type t JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace
          WHERE n.nspname !~ '^pg_' AND n.nspname <> 'information_schema' AND (t.typtype IN ('e','d','r')
                OR t.typtype = 'c' AND EXISTS (SELECT 1 FROM pg_catalog.pg_class r
                                                WHERE r.oid = t.typrelid AND r.relkind = 'c'))"
    );
    let rows = c.query(&q, &[]).await.map_err(describe)?;
    let list = rows
        .iter()
        .map(|r| {
            let kind = ObjectKind::from_code(&r.get::<_, String>(2));
            (Object { schema: r.get(0), name: r.get(1), kind, oid: r.get(3), flavor: Default::default() }, r.get(4))
        })
        .collect();
    let q = "SELECT a.attrelid, a.attname::text, pg_catalog.format_type(a.atttypid, a.atttypmod),
                    CASE WHEN EXISTS (SELECT 1 FROM pg_catalog.pg_index i WHERE i.indrelid = a.attrelid
                                       AND i.indisprimary AND a.attnum = ANY(i.indkey)) THEN 'P'
                         WHEN EXISTS (SELECT 1 FROM pg_catalog.pg_index i WHERE i.indrelid = a.attrelid
                                       AND i.indisunique AND i.indnatts = 1 AND i.indkey[0] = a.attnum) THEN 'U'
                         ELSE '' END
               FROM pg_catalog.pg_attribute a
               JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
              WHERE c.relkind IN ('r','p','v','m','f') AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
                AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attrelid, a.attnum";
    let mut columns: HashMap<u32, Vec<ColumnInfo>> = HashMap::new();
    for r in c.query(q, &[]).await.map_err(describe)? {
        let mark = match r.get::<_, String>(3).as_str() {
            "P" => "[P]",
            "U" => "[U]",
            _ => "",
        };
        let column = ColumnInfo { name: r.get(1), data_type: crate::format::type_name(r.get(2)), mark };
        columns.entry(r.get(0)).or_default().push(column);
    }
    Ok(Index::new(list).with_columns(columns))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_names_but_not_columns_strings_or_comments() {
        let object = |schema: &str, name: &str, kind| Object { schema: schema.into(), name: name.into(), kind, oid: 0, flavor: Default::default() };
        let index = Index::new(vec![
            (object("public", "usuario", ObjectKind::Table), true),
            (object("admin", "rol", ObjectKind::View), false),
            (object("public", "total(a integer)", ObjectKind::Function), true),
            (object("public", "Estado", ObjectKind::Type), true),
        ]);
        let found = |sql: &str| -> Vec<String> { index.references(sql).iter().map(|r| sql[r.range.clone()].into()).collect() };
        assert_eq!(found("SELECT * FROM usuario"), ["usuario"]);
        assert_eq!(found("select u.usuario, Usuario.id from public.usuario u"), ["Usuario", "public.usuario"]);
        assert_eq!(found("select 'usuario' -- usuario\n, total (1), total from rol, admin.rol"), ["total", "admin.rol"]);
        assert_eq!(found("insert into usuario (a) select x::\"Estado\", x::estado"), ["usuario", "\"Estado\""]);
    }
}
