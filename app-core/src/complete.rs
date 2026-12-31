//! Autocompletado de columnas después de `alias.` o `tabla.`, y de objetos
//! cuando se pide.
use crate::i18n::{tr};
use super::{
    catalog::ObjectKind,
    sql::{self, Kind},
    symbols::{ColumnInfo, Index},
};

#[derive(Debug, PartialEq)]
pub struct Completion {
    /// Byte donde empieza lo ya escrito de la columna.
    pub start: usize,
    /// En orden alfabético.
    pub columns: Vec<ColumnInfo>,
    /// Se ofrece «todas» (`*`): aún no se escribió ninguna letra.
    pub all: bool,
    /// Son objetos: `name` ya es el texto que se inserta.
    pub objects: bool,
    /// `name` ya es el texto que se inserta.
    pub ready: bool,
}

/// Nombre tal como lo entiende PostgreSQL.
fn folded(kind: Kind, part: &str) -> Option<String> {
    match kind {
        Kind::Word => Some(part.to_lowercase()),
        Kind::Ident if part.len() > 1 => Some(part[1..part.len() - 1].replace("\"\"", "\"")),
        _ => None,
    }
}

/// Límites de la sentencia que contiene `cursor`.
fn statement_at(text: &str, cursor: usize) -> (usize, usize) {
    let (mut start, mut position) = (0, 0);
    for (kind, part) in sql::tokens(text) {
        position += part.len();
        if kind == Kind::Semicolon {
            if position > cursor {
                return (start, position - 1);
            }
            start = position;
        }
    }
    (start, text.len())
}

/// Tabla o vista a la que se refiere `name`: primero como alias, luego por su nombre.
fn table_of(statement: &str, index: &Index, name: &str) -> Option<u32> {
    let relations: Vec<_> = index
        .references(statement)
        .into_iter()
        .filter(|r| r.object.kind.has_rows())
        .collect();
    let alias = relations.iter().find(|r| {
        let mut after = sql::tokens(&statement[r.range.end..]).into_iter().filter(|t| !matches!(t.0, Kind::Space | Kind::Comment));
        let mut next = after.next();
        if next.is_some_and(|t| t.1.eq_ignore_ascii_case("as")) {
            next = after.next();
        }
        next.and_then(|(kind, part)| folded(kind, part)).is_some_and(|a| a == name)
    });
    let by_name = || relations.iter().find(|r| r.object.name == name && r.object.kind != ObjectKind::Sequence);
    alias.or_else(by_name).map(|r| r.object.oid)
}

/// `cursor` en bytes. `None` si no hay nada que ofrecer.
pub fn columns(text: &str, cursor: usize, index: &Index) -> Option<Completion> {
    let before = text.get(..cursor)?;
    let tokens = sql::tokens(before);
    let mut tail = tokens.iter().rev();
    let mut last = tail.next()?;
    // Lo ya escrito de la columna, si lo hay.
    let mut prefix = "";
    if matches!(last.0, Kind::Word | Kind::Keyword) {
        prefix = last.1;
        last = tail.next()?;
    }
    if last.1 != "." {
        return None;
    }
    let &(kind, part) = tail.next()?;
    let qualifier = folded(kind, part)?;
    // `esquema.tabla.` se busca como tabla calificada.
    let raw_schema = tail.next().filter(|t| t.1 == ".").and_then(|_| tail.next());
    let schema = raw_schema.and_then(|&(k, p)| folded(k, p));
    let (from, to) = statement_at(text, cursor);
    let oid = match schema {
        Some(s) => index.table(&s, &qualifier).map(|o| o.oid),
        None => table_of(&text[from..to], index, &qualifier),
    }?;
    let wanted = prefix.to_lowercase();
    let table = index.columns(oid);
    let mut columns: Vec<ColumnInfo> =
        table.iter().filter(|c| c.name.to_lowercase().starts_with(&wanted)).cloned().collect();
    columns.sort_by_key(|c| c.name.to_lowercase());
    // Si ya está escrita entera, Intro debe seguir siendo un salto de línea.
    let complete = columns.len() == 1 && columns[0].name == prefix;
    let all = prefix.is_empty() && table.len() > 1;
    (!columns.is_empty() && !complete).then_some(Completion { start: cursor - prefix.len(), columns, all, objects: false, ready: false })
}

fn kind_name(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => tr("tabla"),
        ObjectKind::View => tr("vista"),
        ObjectKind::MaterializedView => tr("vista mat."),
        ObjectKind::ForeignTable => tr("foránea"),
        ObjectKind::Sequence => tr("secuencia"),
        ObjectKind::Function => tr("función"),
        ObjectKind::Type => tr("tipo"),
        ObjectKind::Index => tr("índice"),
        ObjectKind::Trigger => "trigger",
    }
}

/// Objetos cuyo nombre contiene lo escrito antes del cursor; tras `esquema.`,
/// solo los suyos. `data_type` trae el esquema y los argumentos.
pub fn objects(text: &str, cursor: usize, index: &Index) -> Option<Completion> {
    let before = text.get(..cursor)?;
    let tokens = sql::tokens(before);
    let mut tail = tokens.iter().rev().peekable();
    let mut prefix = "";
    if let Some(&&(Kind::Word | Kind::Keyword, part)) = tail.peek() {
        prefix = part;
        tail.next();
    }
    let schema = match tail.next() {
        Some(&(Kind::Comment, _)) if prefix.is_empty() => return None,
        Some(&(Kind::Str, part)) if prefix.is_empty() && !part.ends_with('\'') => return None,
        Some(&(_, ".")) => {
            let &(kind, part) = tail.next()?;
            Some(folded(kind, part)?)
        }
        _ => None,
    };
    let wanted = prefix.to_lowercase();
    let mut found: Vec<(bool, bool, String, ColumnInfo)> = index
        .objects()
        // Un trigger no se nombra en una consulta.
        .filter(|(o, _)| o.kind != ObjectKind::Trigger && schema.as_ref().is_none_or(|s| *s == o.schema))
        .filter_map(|(o, visible)| {
            let (base, arguments) = match (o.kind, o.name.split_once('(')) {
                (ObjectKind::Function, Some((base, rest))) => (base, Some(rest.trim_end_matches(')'))),
                _ => (o.name.as_str(), None),
            };
            let lower = base.to_lowercase();
            if !lower.contains(&wanted) {
                return None;
            }
            let mut name = written(base);
            if !visible && schema.is_none() {
                name = format!("{}.{name}", written(&o.schema));
            }
            if o.kind == ObjectKind::Function {
                name += "()";
            }
            let detail = match arguments {
                Some(a) => format!("{}  ({a})", o.schema),
                None => o.schema.clone(),
            };
            let item = ColumnInfo { name, data_type: detail, mark: kind_name(o.kind) };
            Some((!lower.starts_with(&wanted), !visible, lower, item))
        })
        .collect();
    // Primero los que empiezan así y los que no necesitan esquema.
    found.sort_by(|a, b| (a.0, a.1, &a.2, &a.3.data_type).cmp(&(b.0, b.1, &b.2, &b.3.data_type)));
    let columns: Vec<ColumnInfo> = found.into_iter().map(|f| f.3).collect();
    (!columns.is_empty()).then_some(Completion { start: cursor - prefix.len(), columns, all: false, objects: true, ready: true })
}

/// Lo que se ofrece en el cursor: las columnas tras un punto y, si se pidió la
/// lista (`list`), las de las tablas de la consulta o los objetos de la base.
pub fn suggest(text: &str, cursor: usize, index: &Index, list: bool) -> Option<Completion> {
    columns(text, cursor, index).or_else(|| {
        list.then(|| in_query(text, cursor, index).or_else(|| objects(text, cursor, index))).flatten()
    })
}

/// Donde va una columna (`WHERE`, `ON`, la lista de `SELECT`, `ORDER BY`…), las
/// de las tablas de la consulta. Con varias tablas van con su alias.
pub fn in_query(text: &str, cursor: usize, index: &Index) -> Option<Completion> {
    let before = text.get(..cursor)?;
    let (from, to) = statement_at(text, cursor);
    let mut tokens = sql::tokens(before.get(from..)?);
    let mut prefix = "";
    if let Some(&(Kind::Word | Kind::Keyword, part)) = tokens.last() {
        prefix = part;
        tokens.pop();
    }
    // Dentro de un comentario o un texto, o tras un punto, no toca.
    match tokens.last() {
        Some(&(Kind::Comment, _)) if prefix.is_empty() => return None,
        Some(&(Kind::Str, part)) if prefix.is_empty() && !part.ends_with('\'') => return None,
        Some(&(_, ".")) => return None,
        _ => {}
    }
    let words: Vec<String> =
        tokens.iter().filter(|t| !matches!(t.0, Kind::Space | Kind::Comment)).map(|t| t.1.to_lowercase()).collect();
    let mut depth = 0;
    let mut clause = false;
    for (i, word) in words.iter().enumerate().rev() {
        match word.as_str() {
            ")" => depth += 1,
            "(" if depth > 0 => depth -= 1,
            // `INSERT INTO t (|`: las columnas de `t`.
            "(" if words[..i].iter().rev().take(4).any(|w| w == "into") => {
                clause = true;
                break;
            }
            "where" | "on" | "having" | "by" | "select" | "set" | "returning" if depth == 0 => {
                clause = true;
                break;
            }
            "from" | "join" | "into" | "update" | "table" if depth == 0 => break,
            _ => {}
        }
    }
    if !clause {
        return None;
    }
    let statement = &text[from..to];
    let (inner_from, inner_to) = subquery_at(statement, cursor - from);
    let all = sql::sources(statement);
    let resolve = |list: &[&sql::TableRef]| -> Vec<(String, u32)> {
        list.iter()
            .filter_map(|s| {
                let object = match &s.schema {
                    Some(schema) => index.table(schema, &s.name),
                    None => {
                        let name = sql::ident(&s.name);
                        index.references(&name).first().map(|r| r.object)
                    }
                }?;
                let label = s.alias.clone().unwrap_or_else(|| s.name.clone());
                object.kind.has_rows().then_some((label, object.oid))
            })
            .collect()
    };
    // Primero las de la subconsulta donde está el cursor; si no, las de fuera.
    let inner: Vec<_> = all.iter().filter(|s| s.at >= inner_from && s.at < inner_to).collect();
    let mut tables = resolve(&inner);
    if tables.is_empty() {
        tables = resolve(&all.iter().collect::<Vec<_>>());
    }
    let wanted = prefix.to_lowercase();
    let several = tables.len() > 1;
    let mut columns = Vec::new();
    for (label, oid) in &tables {
        for c in index.columns(*oid) {
            if !c.name.to_lowercase().starts_with(&wanted) {
                continue;
            }
            let mut column = c.clone();
            column.name = written(&c.name);
            if several {
                column.name = format!("{}.{}", written(label), column.name);
            }
            columns.push(column);
        }
    }
    columns.sort_by_key(|c| c.name.to_lowercase());
    let complete = columns.len() == 1 && columns[0].name == prefix;
    (!columns.is_empty() && !complete)
        .then_some(Completion { start: cursor - prefix.len(), columns, all: false, objects: false, ready: true })
}

/// Límites de la subconsulta más interior que contiene `cursor`; si no hay
/// ninguna, toda la sentencia.
fn subquery_at(statement: &str, cursor: usize) -> (usize, usize) {
    let tokens: Vec<_> = sql::tokens(statement);
    let mut position = 0;
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut best: Option<(usize, usize)> = None;
    for (i, (kind, part)) in tokens.iter().enumerate() {
        if *part == "(" {
            let next = tokens[i + 1..].iter().find(|t| !matches!(t.0, Kind::Space | Kind::Comment));
            open.push((position, next.is_some_and(|t| t.1.eq_ignore_ascii_case("select"))));
        } else if *part == ")" && *kind != Kind::Str {
            if let Some((start, true)) = open.pop() {
                if start < cursor && cursor <= position && best.is_none() {
                    best = Some((start, position));
                }
            }
        }
        position += part.len();
    }
    // Una subconsulta todavía sin cerrar.
    best.or_else(|| open.iter().rev().find(|o| o.1 && o.0 < cursor).map(|o| (o.0, statement.len())))
        .unwrap_or((0, statement.len()))
}

/// La columna como hay que escribirla en SQL.
pub fn written(column: &str) -> String {
    let plain = column.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && column.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !sql::tokens(column).iter().any(|t| t.0 == Kind::Keyword);
    if plain {
        column.into()
    } else {
        sql::ident(column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Object;
    use std::collections::HashMap;

    #[test]
    fn lists_objects_matching_what_is_written() {
        let object = |schema: &str, name: &str, kind| Object { schema: schema.into(), name: name.into(), kind, oid: 1, flavor: Default::default() };
        let index = Index::new(vec![
            (object("public", "usuario", ObjectKind::Table), true),
            (object("public", "v_usuario", ObjectKind::View), true),
            (object("ventas", "Usuarios", ObjectKind::Table), false),
            (object("public", "fn_usuario(_id integer)", ObjectKind::Function), true),
        ]);
        let ask = |text: &str| -> Vec<String> {
            objects(text, text.len(), &index).map_or_else(Vec::new, |c| c.columns.into_iter().map(|c| c.name).collect())
        };
        assert_eq!(ask("select * from usu"), ["usuario", "ventas.\"Usuarios\"", "fn_usuario()", "v_usuario"]);
        assert_eq!(ask("select * from ").len(), 4);
        assert_eq!(ask("select * from ventas."), ["\"Usuarios\""]);
        assert!(ask("-- usu").is_empty() && ask("select 'x ").is_empty() && ask("zzz").is_empty());
    }

    #[test]
    fn suggests_the_columns_of_the_tables_in_the_query() {
        let object = |name: &str, oid| Object { schema: "public".into(), name: name.into(), kind: ObjectKind::Table, oid, flavor: Default::default() };
        let column = |n: &str| ColumnInfo { name: n.to_string(), data_type: "text".into(), mark: "" };
        let index = Index::new(vec![(object("rut", 1), true), (object("rol", 2), true)])
            .with_columns(HashMap::from([(1, vec![column("idrut"), column("rut")]), (2, vec![column("clave")])]));
        let ask = |marked: &str| -> Vec<String> {
            let cursor = marked.find('|').unwrap();
            let text = marked.replace('|', "");
            suggest(&text, cursor, &index, true).map_or_else(Vec::new, |c| c.columns.into_iter().map(|c| c.name).collect())
        };
        assert_eq!(ask("select * from rut where |"), ["idrut", "rut"]);
        assert_eq!(ask("select * from rut where rut = '1' and id|"), ["idrut"]);
        assert_eq!(ask("select | from rut r"), ["idrut", "rut"]);
        assert_eq!(ask("select * from rut r join rol x on |"), ["r.idrut", "r.rut", "x.clave"]);
        assert_eq!(ask("select * from rol where clave in (select | from rut)"), ["idrut", "rut"]);
        assert_eq!(ask("update rut set |"), ["idrut", "rut"]);
        assert_eq!(ask("insert into rut (|"), ["idrut", "rut"]);
        assert_eq!(ask("select 1 from rol; select * from rut order by i|"), ["idrut"]);
        // Tras `from` se ofrecen objetos, y sin pedir la lista no sale nada.
        assert_eq!(ask("select * from r|"), ["rol", "rut"]);
        assert!(suggest("select * from rut where ", 24, &index, false).is_none());
    }

    #[test]
    fn suggests_columns_for_aliases_and_tables() {
        let object = |name: &str, oid| Object { schema: "public".into(), name: name.into(), kind: ObjectKind::Table, oid, flavor: Default::default() };
        let column = |n: &str| ColumnInfo { name: n.to_string(), data_type: "text".into(), mark: "" };
        let index = Index::new(vec![(object("usuario", 1), true), (object("rol", 2), true)])
            .with_columns(HashMap::from([(1, vec![column("id"), column("nombre")]), (2, vec![column("clave")])]));
        // `|` marca el cursor.
        let ask = |marked: &str| -> Vec<String> {
            let cursor = marked.find('|').unwrap();
            let text = marked.replace('|', "");
            columns(&text, cursor, &index).map_or_else(Vec::new, |c| c.columns.into_iter().map(|c| c.name).collect())
        };
        assert_eq!(ask("select u.| from usuario u"), ["id", "nombre"]);
        assert_eq!(ask("select * from usuario as U where u.no|"), ["nombre"]);
        assert_eq!(ask("select usuario.| from usuario"), ["id", "nombre"]);
        assert_eq!(ask("select public.rol.|"), ["clave"]);
        assert_eq!(ask("select x.| from usuario x join rol r on true"), ["id", "nombre"]);
        assert_eq!(ask("select r.| from usuario u, rol r"), ["clave"]);
        assert!(columns("select u. from usuario u", 9, &index).unwrap().all);
        // Cada sentencia tiene sus propios alias.
        assert_eq!(ask("select 1 from rol u; select u.| from usuario u"), ["id", "nombre"]);
        for none in ["select 'u.|' from usuario u", "-- u.|", "select 1.|", "select z.| from usuario u", "select u.nombre| from usuario u"] {
            assert!(ask(none).is_empty(), "{none}");
        }
        assert_eq!((written("nombre"), written("Nombre"), written("order")), ("nombre".into(), "\"Nombre\"".into(), "\"order\"".into()));
    }
}
