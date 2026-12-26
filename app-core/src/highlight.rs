//! Qué color le corresponde a cada trozo de SQL.
use crate::sql::{self, Kind, TYPES};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Plain,
    Keyword,
    Type,
    Function,
    Operator,
    Str,
    Number,
    Comment,
}

/// Palabras de PL/pgSQL y de DDL que solo interesan para el color: el formateador
/// no las pasa a mayúsculas.
const MORE_KEYWORDS: &[&str] = &[
    "access", "after", "before", "cache", "close", "continue", "cost", "cursor", "declare", "deferrable", "deferred",
    "domain", "each", "elsif", "enum", "exception", "execute", "exit", "fetch", "foreach", "found", "generated",
    "identity", "immutable", "increment", "initially", "instead", "loop", "maxvalue", "minvalue", "new", "no", "notice",
    "nothing", "of", "old", "open", "out", "owner", "perform", "raise", "range", "restrict", "return", "returns", "row", "rows",
    "security", "sequence", "stable", "start", "statement", "stored", "strict", "temp", "temporary", "trigger", "type",
    "unlogged", "volatile", "while", "zone",
];

/// Parte el texto en trozos con su color. El cuerpo entre `$…$` de una función
/// se colorea por dentro, no como una cadena.
pub fn paint(text: &str) -> Vec<(Paint, &str)> {
    let tokens = sql::tokens(text);
    let mut out = Vec::with_capacity(tokens.len());
    for (i, &(kind, part)) in tokens.iter().enumerate() {
        let next = tokens[i + 1..].iter().find(|t| t.0 != Kind::Space).map(|t| t.1);
        let lower = part.to_ascii_lowercase();
        let known = |list: &[&str]| list.contains(&lower.as_str());
        let paint = match kind {
            Kind::Str => match dollar_body(part) {
                Some((tag, body)) => {
                    out.push((Paint::Str, tag));
                    out.extend(paint(body));
                    out.push((Paint::Str, &part[tag.len() + body.len()..]));
                    continue;
                }
                None => Paint::Str,
            },
            Kind::Comment => Paint::Comment,
            Kind::Number => Paint::Number,
            // `left(…)` y `replace(…)` son funciones, no palabras reservadas.
            Kind::Keyword if next == Some("(") && matches!(lower.as_str(), "left" | "right" | "replace") => {
                Paint::Function
            }
            Kind::Keyword => Paint::Keyword,
            Kind::Word if known(TYPES) => Paint::Type,
            Kind::Word if known(MORE_KEYWORDS) => Paint::Keyword,
            Kind::Word if next == Some("(") => Paint::Function,
            Kind::Symbol if "+-*/<>=~!@#%^&|:".contains(part) => Paint::Operator,
            _ => Paint::Plain,
        };
        out.push((paint, part));
    }
    out
}

/// `$tag$cuerpo$tag$` → (`$tag$`, `cuerpo`).
fn dollar_body(part: &str) -> Option<(&str, &str)> {
    let end = part.strip_prefix('$')?.find('$')? + 2;
    let tag = &part[..end];
    let body = &part[end..];
    Some((tag, body.strip_suffix(tag).unwrap_or(body)))
}
