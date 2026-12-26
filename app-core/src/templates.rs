//! Plantillas de teclado: una combinación corta seguida de un espacio se
//! sustituye por su texto.
use super::sql::{self, Kind};
use serde_json::{json, Value};

pub const CURSOR: &str = "{cursor}";
pub const DATE: &str = "{fecha}";
pub const TIME: &str = "{hora}";

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub abbreviation: String,
    pub expansion: String,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Case {
    #[default]
    AsIs,
    Upper,
    Lower,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Templates {
    pub list: Vec<Template>,
    pub case: Case,
}

impl Default for Templates {
    fn default() -> Self {
        let list = [
            ("s*", "SELECT * FROM {cursor}"),
            ("sel", "SELECT {cursor}\nFROM "),
            ("c*", "SELECT count(*) FROM {cursor}"),
            ("wh", "WHERE {cursor}"),
            ("ob", "ORDER BY {cursor}"),
            ("gb", "GROUP BY {cursor}"),
            ("ij", "INNER JOIN {cursor} ON "),
            ("lj", "LEFT JOIN {cursor} ON "),
            ("ins", "INSERT INTO {cursor} () VALUES ();"),
            ("upd", "UPDATE {cursor} SET  WHERE ;"),
            ("del", "DELETE FROM {cursor} WHERE ;"),
        ];
        let list = list
            .map(|(a, e)| Template { abbreviation: a.into(), expansion: e.into(), active: true })
            .to_vec();
        Self { list, case: Case::AsIs }
    }
}

impl Templates {
    pub fn to_json(&self) -> String {
        let list: Vec<Value> = self
            .list
            .iter()
            .map(|t| json!({"abbreviation": t.abbreviation, "expansion": t.expansion, "active": t.active}))
            .collect();
        let case = match self.case {
            Case::AsIs => "asis",
            Case::Upper => "upper",
            Case::Lower => "lower",
        };
        json!({"case": case, "list": list}).to_string()
    }

    pub fn from_json(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let list = v["list"]
            .as_array()?
            .iter()
            .map(|t| {
                Some(Template {
                    abbreviation: t["abbreviation"].as_str()?.into(),
                    expansion: t["expansion"].as_str()?.into(),
                    active: t["active"].as_bool()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let case = match v["case"].as_str()? {
            "upper" => Case::Upper,
            "lower" => Case::Lower,
            _ => Case::AsIs,
        };
        Some(Self { list, case })
    }

    /// `cursor` es el byte que sigue al espacio recién escrito. Devuelve el
    /// texto nuevo y dónde queda el cursor. `now` da la fecha y la hora.
    pub fn expand(&self, text: &str, cursor: usize, now: &dyn Fn() -> (String, String)) -> Option<(String, usize)> {
        let before = text.get(..cursor)?.strip_suffix(' ')?;
        let start = before
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace() || "(),;".contains(*c))
            .map_or(0, |(i, c)| i + c.len_utf8());
        let word = &before[start..];
        let template = self
            .list
            .iter()
            .find(|t| t.active && !t.abbreviation.is_empty() && t.abbreviation.to_lowercase() == word.to_lowercase())?;
        // Dentro de un comentario, una cadena o un nombre entre comillas no se toca.
        let mut at = 0;
        for (kind, token) in sql::tokens(text) {
            at += token.len();
            if at > start {
                if matches!(kind, Kind::Comment | Kind::Str) || token.starts_with('"') {
                    return None;
                }
                break;
            }
        }
        // Las marcas se apartan para que el cambio de mayúsculas no las altere.
        let body = template.expansion.replace(CURSOR, "\u{1}").replace(DATE, "\u{2}").replace(TIME, "\u{3}");
        let body = match self.case {
            Case::AsIs => body,
            Case::Upper => body.to_uppercase(),
            Case::Lower => body.to_lowercase(),
        };
        let (date, time) =
            if body.contains(['\u{2}', '\u{3}']) { now() } else { (String::new(), String::new()) };
        let body = body.replace('\u{2}', &date).replace('\u{3}', &time);
        let offset = body.find('\u{1}');
        let body = body.replace('\u{1}', "");
        let position = start + offset.unwrap_or(body.len());
        Some((format!("{}{body}{}", &text[..start], &text[cursor..]), position))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(t: &Templates, text: &str) -> Option<(String, usize)> {
        t.expand(text, text.len(), &|| ("2000-01-02".into(), "03:04".into()))
    }

    #[test]
    fn abbreviation_plus_space_expands_outside_strings_and_comments() {
        let mut t = Templates::default();
        assert_eq!(expand(&t, "S* "), Some(("SELECT * FROM ".into(), 14)));
        assert_eq!(expand(&t, "x;\nij "), Some(("x;\nINNER JOIN  ON ".into(), 14)));
        for quiet in ["-- s* ", "select 's* ", "/* s* ", "\"s* ", "u.ob ", "nada "] {
            assert_eq!(expand(&t, quiet), None, "{quiet}");
        }
        t.case = Case::Lower;
        t.list[0].expansion = "SELECT {fecha} {hora}{cursor};".into();
        assert_eq!(expand(&t, "s* "), Some(("select 2000-01-02 03:04;".into(), 23)));
        t.list[0].active = false;
        assert_eq!(expand(&t, "s* "), None);
        assert_eq!(Templates::from_json(&t.to_json()), Some(t));
    }
}
