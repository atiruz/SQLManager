//! Utilidades de texto SQL: tokens, separación de sentencias, comillas.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Space,
    Comment,
    Str,
    Ident,
    Number,
    Keyword,
    Word,
    Semicolon,
    Symbol,
}

/// Nombres de tipos incorporados.
pub const TYPES: &[&str] = &[
    "bigint", "bigserial", "bit", "bool", "boolean", "box", "bytea", "char", "character", "cidr", "date", "decimal",
    "double", "float", "float4", "float8", "inet", "int", "int2", "int4", "int8", "integer", "interval", "json",
    "jsonb", "money", "name", "numeric", "oid", "precision", "real", "record", "regclass", "serial", "smallint",
    "text", "time", "timestamp", "timestamptz", "uuid", "varchar", "varying", "void", "xml",
];

const KEYWORDS: &[&str] = &[
    "add", "all", "alter", "analyze", "and", "any", "array", "as", "asc", "begin", "between", "by",
    "cascade", "case", "cast", "check", "column", "commit", "conflict", "constraint", "copy",
    "create", "cross", "database", "default", "delete", "desc", "distinct", "do", "drop", "else",
    "end", "except", "exists", "explain", "false", "filter", "for", "foreign", "from", "full",
    "function", "grant", "group", "having", "if", "ilike", "in", "index", "inner", "insert",
    "intersect", "into", "is", "join", "key", "language", "lateral", "left", "like", "limit",
    "materialized", "merge", "not", "null", "offset", "on", "or", "order", "outer", "over",
    "partition", "primary", "procedure", "references", "replace", "returning", "revoke", "right",
    "role", "rollback", "schema", "select", "sequence", "set", "table", "then", "to", "trigger",
    "true", "truncate", "type", "union", "unique", "update", "user", "using", "vacuum", "values",
    "view", "when", "where", "window", "with",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Divide el texto en tokens contiguos que, concatenados, reproducen la entrada.
pub fn tokens(s: &str) -> Vec<(Kind, &str)> {
    let mut out: Vec<(Kind, &str)> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap_or(' ');
        let (kind, len) = if c.is_whitespace() {
            (Kind::Space, rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len()))
        } else if rest.starts_with("--") {
            (Kind::Comment, rest.find('\n').unwrap_or(rest.len()))
        } else if rest.starts_with("/*") {
            (Kind::Comment, block_comment(rest))
        } else if c == '\'' {
            // En E'...' la barra invertida escapa la comilla.
            let escapes = matches!(out.last(), Some((Kind::Word, w)) if w.eq_ignore_ascii_case("e"));
            (Kind::Str, quoted(rest, b'\'', escapes))
        } else if c == '"' {
            (Kind::Ident, quoted(rest, b'"', false))
        } else if let Some(len) = dollar_quoted(rest) {
            (Kind::Str, len)
        } else if c == ';' {
            (Kind::Semicolon, 1)
        } else if is_word(c) {
            let len = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
            let word = &rest[..len];
            let kind = if c.is_ascii_digit() {
                Kind::Number
            } else if KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(word)) {
                Kind::Keyword
            } else {
                Kind::Word
            };
            (kind, len)
        } else {
            (Kind::Symbol, c.len_utf8())
        };
        out.push((kind, &rest[..len]));
        i += len;
    }
    out
}

fn block_comment(s: &str) -> usize {
    let (b, mut depth, mut i) = (s.as_bytes(), 0, 0);
    while i + 1 < b.len() {
        match &b[i..i + 2] {
            b"/*" => {
                depth += 1;
                i += 2;
            }
            b"*/" => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    s.len()
}

fn quoted(s: &str, q: u8, escapes: bool) -> usize {
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() {
        if escapes && b[i] == b'\\' {
            i += 2;
        } else if b[i] == q {
            if b.get(i + 1) == Some(&q) {
                i += 2;
            } else {
                return i + 1;
            }
        } else {
            i += 1;
        }
    }
    s.len()
}

fn dollar_quoted(s: &str) -> Option<usize> {
    let after = s.strip_prefix('$')?;
    let end = after.find('$')?;
    let tag = &after[..end];
    if tag.starts_with(|c: char| c.is_ascii_digit()) || !tag.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let delim = &s[..end + 2];
    Some(s[delim.len()..].find(delim).map_or(s.len(), |p| p + 2 * delim.len()))
}

/// Sentencias con contenido (sin el punto y coma final).
pub fn statements(s: &str) -> Vec<&str> {
    let (mut out, mut start, mut pos, mut content) = (Vec::new(), 0, 0, false);
    for (kind, text) in tokens(s) {
        match kind {
            Kind::Semicolon => {
                if content {
                    out.push(s[start..pos].trim());
                }
                start = pos + 1;
                content = false;
            }
            Kind::Space | Kind::Comment => {}
            _ => content = true,
        }
        pos += text.len();
    }
    if content {
        out.push(s[start..].trim());
    }
    out
}

/// Oculta las contraseñas literales antes de guardar el SQL en el historial.
pub fn redact(s: &str) -> String {
    // La mayoría de los textos no la mencionan y no hace falta analizarlos.
    if !s.as_bytes().windows(8).any(|w| w.eq_ignore_ascii_case(b"password")) {
        return s.to_string();
    }
    let mut secret_next = false;
    tokens(s)
        .into_iter()
        .map(|(kind, text)| match kind {
            Kind::Word | Kind::Keyword => {
                // `E'..'` es parte del literal que sigue a PASSWORD.
                if !(secret_next && text.eq_ignore_ascii_case("e")) {
                    secret_next = text.eq_ignore_ascii_case("password");
                }
                text
            }
            Kind::Str if secret_next => {
                secret_next = false;
                "'***'"
            }
            Kind::Space | Kind::Comment => text,
            _ => {
                secret_next = false;
                text
            }
        })
        .collect()
}

/// Palabras que PostgreSQL no admite como nombre sin comillas (las reservadas y
/// las de función o tipo de `pg_get_keywords`).
const RESERVED: &str = "all analyse analyze and any array as asc asymmetric authorization binary both case cast \
    check collate collation column concurrently constraint create cross current_catalog current_date current_role \
    current_schema current_time current_timestamp current_user default deferrable desc distinct do else end except \
    false fetch for foreign freeze from full grant group having ilike in initially inner intersect into is isnull \
    join lateral leading left like limit localtime localtimestamp natural not notnull null offset on only or order \
    outer overlaps placing primary references returning right select session_user similar some symmetric \
    system_user table tablesample then to trailing true union unique user using variadic verbose when where \
    window with";

/// El nombre tal como se escribe en SQL: con comillas solo si sin ellas
/// significaría otra cosa (mayúsculas, espacios, signos o palabra reservada).
pub fn ident(name: &str) -> String {
    // PostgreSQL solo pasa a minúsculas lo que va sin comillas; `ñ` o `á` se conservan.
    let letter = |c: char| c == '_' || c.is_alphabetic() && !c.is_uppercase();
    let mut chars = name.chars();
    let plain = chars.next().is_some_and(letter)
        && chars.all(|c| letter(c) || c.is_ascii_digit() || c == '$')
        && !RESERVED.split_whitespace().any(|w| w == name);
    if plain {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('"', "\"\""))
    }
}

pub fn qualified(schema: &str, name: &str) -> String {
    format!("{}.{}", ident(schema), ident(name))
}

pub fn literal(value: &str) -> String {
    if value.contains('\\') {
        format!("E'{}'", value.replace('\\', "\\\\").replace('\'', "''"))
    } else {
        format!("'{}'", value.replace('\'', "''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_only_when_needed() {
        for plain in ["cliente", "id_2", "año", "name", "value"] {
            assert_eq!(ident(plain), plain);
        }
        for quoted in ["Cliente", "idProceso", "2x", "con espacio", "a-b", "user", "order", ""] {
            assert_eq!(ident(quoted), format!("\"{quoted}\""));
        }
    }

    #[test]
    fn splits_respecting_quotes_and_comments() {
        let s = "select ';' , \"a;b\" -- x;\n; /* ; /* ; */ */ ; do $f$ begin; end $f$; select E'\\';'";
        assert_eq!(statements(s).len(), 3, "{:?}", statements(s));
        assert_eq!(tokens(s).iter().map(|t| t.1).collect::<String>(), s);
    }

    #[test]
    fn redacts_passwords() {
        let r = redact("alter role a password 'secreto'; create user b encrypted password E'x\\'y'");
        assert!(!r.contains("secreto") && !r.contains("x\\'y"), "{r}");
        assert_eq!(redact("select 'password', 'x'"), "select 'password', 'x'");
    }

    #[test]
    fn quoting() {
        assert_eq!(qualified("a\"b", "c"), "\"a\"\"b\".c");
        assert_eq!(literal("o'k\\"), "E'o''k\\\\'");
    }
}
