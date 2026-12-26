//! Parámetros `:nombre` de una consulta.
use super::sql::{self, Kind};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Value {
    pub text: String,
    pub null: bool,
    /// Se inserta tal cual, sin comillas.
    pub raw: bool,
}

/// (byte inicial, byte final, nombre). No cuenta `::tipo`, cadenas, comentarios
/// ni los cortes de matriz `a[1:n]`.
fn found(text: &str) -> Vec<(usize, usize, String)> {
    let tokens = sql::tokens(text);
    let (mut out, mut at, mut brackets) = (Vec::new(), 0, 0i32);
    for (i, &(_, token)) in tokens.iter().enumerate() {
        match token {
            "[" => brackets += 1,
            "]" => brackets -= 1,
            ":" if brackets <= 0 => {
                let free = i == 0 || {
                    let (k, p) = tokens[i - 1];
                    k == Kind::Space || (k == Kind::Symbol && p != ":" && p != "]" && p != ")")
                };
                if let Some(&(Kind::Word | Kind::Keyword, name)) = tokens.get(i + 1).filter(|_| free) {
                    out.push((at, at + 1 + name.len(), name.to_string()));
                }
            }
            _ => {}
        }
        at += token.len();
    }
    out
}

/// Nombres en orden de aparición, sin repetir.
pub fn names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, _, name) in found(text) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

pub fn apply(text: &str, values: &HashMap<String, Value>) -> String {
    let mut out = text.to_string();
    for (start, end, name) in found(text).into_iter().rev() {
        let Some(v) = values.get(&name) else { continue };
        let replacement = match v {
            Value { null: true, .. } => "NULL".to_string(),
            Value { raw: true, text, .. } => text.clone(),
            Value { text, .. } => sql::literal(text),
        };
        out.replace_range(start..end, &replacement);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_replaces_only_real_parameters() {
        let q = "select ':no', a::text, m[1:n] from t -- :no\nwhere p = :periodo and x=:x or p = :periodo";
        assert_eq!(names(q), ["periodo", "x"]);
        let values = HashMap::from([
            ("periodo".to_string(), Value { text: "O'1".into(), ..Default::default() }),
            ("x".to_string(), Value { null: true, ..Default::default() }),
        ]);
        assert!(apply(q, &values).ends_with("where p = 'O''1' and x=NULL or p = 'O''1'"));
    }
}
