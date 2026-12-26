//! Formato de consultas: una cláusula por línea, comas al principio y sangría
//! de 2 espacios para subconsultas y uniones anidadas.
use super::{plpgsql, sql::{self, Kind, TYPES}};

const STEP: usize = 2;
/// Palabras que también son nombres de columna habituales: no se tocan.
const KEEP_CASE: &[&str] = &["key", "type", "language", "role", "database", "filter", "window", "column", "user", "schema"];

#[derive(Clone, Copy, PartialEq)]
enum Clause {
    Other,
    Select,
    Condition,
    Update,
    Set,
    Values,
}

struct Frame {
    /// Consulta (lleva saltos de línea) o paréntesis corriente.
    query: bool,
    base: usize,
    clause: Clause,
    /// Uniones que todavía esperan su ON.
    joins: usize,
    between: bool,
    case: usize,
}

impl Frame {
    fn new(query: bool, base: usize) -> Self {
        Self { query, base, clause: Clause::Other, joins: 0, between: false, case: 0 }
    }
    fn indent(&self) -> usize {
        self.base + STEP * self.joins
    }
}

pub(super) struct Token<'a> {
    pub kind: Kind,
    pub text: &'a str,
    pub spaced: bool,
    pub own_line: bool,
    /// Espacios que lo preceden en el original.
    space: &'a str,
}

impl Token<'_> {
    /// Había una línea en blanco antes.
    pub fn blank(&self) -> bool {
        self.space.matches('\n').count() > 1
    }
}

pub(super) fn scan(sql_text: &str) -> Vec<Token<'_>> {
    let (mut out, mut spaced, mut own_line, mut space) = (Vec::new(), false, true, "");
    for (kind, text) in sql::tokens(sql_text) {
        if kind == Kind::Space {
            spaced = true;
            own_line |= text.contains('\n');
            space = text;
            continue;
        }
        out.push(Token { kind, text, spaced, own_line, space });
        (spaced, own_line, space) = (false, false, "");
    }
    out
}

/// Pone un espacio a cada lado de las comparaciones. Se mira el operador
/// entero para no partir `@>`, `->>`, `!~` y similares.
pub(super) fn space_comparisons(tokens: &mut [Token]) {
    let symbol = |t: &Token| t.kind == Kind::Symbol && "+-*/<>=~!@#%^&|`?:".contains(t.text);
    let mut i = 0;
    while i < tokens.len() {
        let mut end = i + 1;
        if symbol(&tokens[i]) {
            while end < tokens.len() && !tokens[end].spaced && symbol(&tokens[end]) {
                end += 1;
            }
            let operator: String = tokens[i..end].iter().map(|t| t.text).collect();
            if matches!(operator.as_str(), "=" | "<>" | "!=" | "<" | ">" | "<=" | ">=") {
                tokens[i].spaced = true;
                if let Some(next) = tokens.get_mut(end) {
                    next.spaced = true;
                }
            }
        }
        i = end;
    }
}

/// Separa las sentencias: por `;` y, si falta, donde empieza en una línea nueva
/// otra consulta que no puede ser continuación de la anterior.
fn split<'a, 'b>(tokens: &'a [Token<'b>]) -> Vec<&'a [Token<'b>]> {
    let (mut parts, mut start, mut depth) = (Vec::new(), 0, 0i32);
    // Primera palabra de la sentencia en curso y si ya tiene su consulta principal.
    let (mut first, mut main, mut previous) = (String::new(), false, String::new());
    for (i, t) in tokens.iter().enumerate() {
        if t.kind == Kind::Comment {
            continue;
        }
        let word = t.text.to_lowercase();
        let starts = matches!(word.as_str(), "select" | "insert" | "update" | "delete" | "with");
        let joined = matches!(
            previous.as_str(),
            "union" | "all" | "intersect" | "except" | "distinct" | "explain" | "analyze" | "verbose" | "as" | "for" | "do"
                | "then" | "on" | "also" | "instead" | "(" | ","
        );
        // `insert … select` y `with … select` son una sola sentencia.
        let complete = match first.as_str() {
            "select" | "update" | "delete" => true,
            "insert" | "with" => main,
            _ => false,
        };
        if starts && t.own_line && depth == 0 && complete && !joined {
            // Los comentarios que la preceden van con ella.
            let mut cut = i;
            while cut > start && tokens[cut - 1].kind == Kind::Comment && tokens[cut - 1].own_line {
                cut -= 1;
            }
            parts.push(&tokens[start..cut]);
            (start, first, main) = (cut, String::new(), false);
        }
        match word.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            ";" => {
                parts.push(&tokens[start..=i]);
                (start, depth, main) = (i + 1, 0, false);
                first.clear();
                previous.clear();
                continue;
            }
            "select" | "values" if depth == 0 && first == "insert" => main = true,
            "select" | "insert" | "update" | "delete" if depth == 0 && first == "with" => main = true,
            _ => {}
        }
        if first.is_empty() {
            first = word.clone();
        }
        previous = word;
    }
    if start < tokens.len() {
        parts.push(&tokens[start..]);
    }
    parts
}

fn formattable(tokens: &[Token]) -> bool {
    let words: Vec<String> =
        tokens.iter().filter(|t| t.kind != Kind::Comment).map(|t| t.text.to_lowercase()).collect();
    match words.first().map(String::as_str) {
        Some("select" | "with" | "insert" | "update" | "delete" | "explain" | "(") => true,
        Some("create") => words.iter().take(6).any(|w| w == "view"),
        _ => false,
    }
}

#[derive(Default)]
pub(super) struct Writer {
    pub out: String,
    /// Salto pendiente con su sangría.
    line: Option<usize>,
    glue: bool,
}

impl Writer {
    pub fn break_at(&mut self, indent: usize) {
        if !self.out.is_empty() {
            self.line = Some(indent);
        }
    }
    pub fn push(&mut self, text: &str, space: bool) {
        match self.line.take() {
            Some(indent) => {
                self.out.truncate(self.out.trim_end_matches(' ').len());
                if !self.out.ends_with('\n') {
                    self.out.push('\n');
                }
                self.out.push_str(&" ".repeat(indent));
            }
            None if space && !self.glue && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) => {
                self.out.push(' ')
            }
            None => {}
        }
        self.glue = false;
        self.out.push_str(text);
    }
}

/// ¿El paréntesis con el que empieza `words` encierra uniones de tablas?
fn groups_joins(words: &[String]) -> bool {
    let mut depth = 0;
    for w in words {
        match w.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            "join" if depth == 1 => return true,
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
    false
}

/// Cómo escribir una sentencia.
#[derive(Clone, Copy)]
pub(super) struct Style {
    pub base: usize,
    /// Consulta: lleva una cláusula por línea.
    pub query: bool,
    /// Dentro de una función: se respetan los saltos del autor donde no hay
    /// cláusulas, `SELECT INTO` va seguido y `UPDATE … SET` en una línea.
    pub procedural: bool,
}

impl Style {
    const PLAIN: Self = Self { base: 0, query: true, procedural: false };
}

/// Palabras de PL/pgSQL que van en mayúsculas dentro de una función.
const PROCEDURAL: &[&str] = &[
    "begin", "if", "then", "elsif", "elseif", "loop", "while", "raise", "exception", "return", "perform", "exit",
    "continue", "true", "false", "foreach", "execute",
];

/// Escribe `VARCHAR` por `character varying` y en mayúsculas los tipos de las
/// conversiones `::tipo`.
pub fn types(sql_text: &str) -> String {
    let tokens = sql::tokens(sql_text);
    let significant: Vec<usize> = (0..tokens.len()).filter(|&i| tokens[i].0 != Kind::Space).collect();
    let mut text: Vec<String> = tokens.iter().map(|t| t.1.to_string()).collect();
    let word = |n: usize| significant.get(n).map_or(String::new(), |&i| tokens[i].1.to_lowercase());
    let mut n = 0;
    while n < significant.len() {
        if word(n) == "character" && word(n + 1) == "varying" {
            let (from, to) = (significant[n], significant[n + 1]);
            text[from] = "VARCHAR".into();
            text[from + 1..=to].iter_mut().for_each(String::clear);
        }
        if word(n) == ":" && word(n + 1) == ":" {
            let mut k = n + 2;
            while TYPES.contains(&word(k).as_str()) || matches!(word(k).as_str(), "with" | "without" | "time" | "zone") {
                let i = significant[k];
                if !text[i].is_empty() {
                    text[i] = text[i].to_uppercase();
                }
                k += 1;
            }
        }
        n += 1;
    }
    text.concat()
}

/// Nombre de un tipo tal como lo da `format_type`: los incorporados en
/// mayúsculas y los del usuario sin tocar.
pub fn type_name(name: &str) -> String {
    let base = name.split(['(', '[']).next().unwrap_or_default();
    let builtin = base
        .split_whitespace()
        .all(|w| TYPES.contains(&w) || matches!(w, "with" | "without" | "time" | "zone"));
    if builtin {
        name.to_uppercase().replace("CHARACTER VARYING", "VARCHAR")
    } else {
        name.to_string()
    }
}

pub(super) fn statement(tokens: &[Token], w: &mut Writer, style: Style) {
    let lower: Vec<String> = tokens.iter().map(|t| t.text.to_lowercase()).collect();
    let word = |i: usize| lower.get(i).map_or("", String::as_str);
    let mut stack = vec![Frame::new(style.query, style.base)];
    let into = style.procedural && lower.iter().any(|w| w == "into");
    let mut pending_prefix = false;
    for (i, t) in tokens.iter().enumerate() {
        if t.kind == Kind::Comment {
            let indent = stack.last().map_or(0, Frame::indent);
            if t.own_line {
                w.break_at(indent);
            }
            w.push(t.text, t.spaced);
            if t.text.starts_with("--") {
                w.break_at(indent);
            }
            continue;
        }
        let previous = if i == 0 { "" } else { word(i - 1) };
        let current = word(i);
        // `left(…)`, `right(…)` y `replace(…)` son funciones.
        let function = matches!(current, "left" | "right" | "replace") && word(i + 1) == "(";
        let procedural = style.procedural
            && (PROCEDURAL.contains(&current)
                || current == "query" && previous == "return"
                || matches!(current, "notice" | "warning") && previous == "raise");
        let keyword = t.kind == Kind::Keyword && !function && !KEEP_CASE.contains(&current);
        let text = if (keyword || procedural) && previous != "." {
            t.text.to_uppercase()
        } else {
            t.text.to_string()
        };
        let outer = stack.len() == 1;
        let Some(f) = stack.last_mut() else { return };
        let clauses = f.query && f.case == 0 && previous != ".";
        if style.procedural && t.own_line && i > 0 && !f.query && w.line.is_none() {
            w.break_at(if current == ")" { style.base } else { style.base + STEP });
        }
        match current {
            "(" => {
                // También se abre en líneas un grupo de uniones: `JOIN (a JOIN b …)`.
                let sub = matches!(word(i + 1), "select" | "with")
                    || matches!(previous, "from" | "join") && groups_joins(&lower[i..]);
                w.push("(", t.spaced);
                let base = if sub {
                    // La sangría cuenta desde la línea donde se abre.
                    let line = w.out.rsplit('\n').next().unwrap_or("");
                    line.len() - line.trim_start().len() + STEP
                } else {
                    f.base
                };
                stack.push(Frame::new(sub, base));
                if sub {
                    w.break_at(base);
                }
                continue;
            }
            ")" => {
                if stack.len() > 1 {
                    if let Some(closed) = stack.pop().filter(|c| c.query) {
                        w.break_at(closed.base.saturating_sub(STEP));
                    }
                }
                w.push(")", t.spaced);
                continue;
            }
            "," if clauses && matches!(f.clause, Clause::Select | Clause::Set | Clause::Values) => {
                w.break_at(f.base);
                w.push(",", false);
                w.glue = true;
                continue;
            }
            "case" => f.case += 1,
            "end" => f.case = f.case.saturating_sub(1),
            "between" => f.between = true,
            "and" if f.between => f.between = false,
            "and" | "or" if clauses && f.clause == Clause::Condition => w.break_at(f.indent()),
            "with" if clauses && previous == "as" => w.break_at(f.base),
            "select" if clauses => {
                w.break_at(f.base);
                f.clause = if into && outer { Clause::Other } else { Clause::Select };
            }
            "from" if clauses && previous != "distinct" && previous != "delete" => {
                w.break_at(f.base);
                (f.clause, f.joins) = (Clause::Other, 0);
            }
            "where" | "having" if clauses => {
                w.break_at(f.base);
                (f.clause, f.joins) = (Clause::Condition, 0);
            }
            "group" | "order" if clauses && word(i + 1) == "by" => {
                w.break_at(f.base);
                f.clause = Clause::Other;
            }
            "limit" | "offset" | "returning" | "union" | "intersect" | "except" if clauses => {
                w.break_at(f.base);
                (f.clause, f.joins) = (Clause::Other, 0);
            }
            "insert" if clauses => {
                w.break_at(f.base);
                f.clause = Clause::Other;
            }
            "values" if clauses => {
                w.break_at(f.base);
                f.clause = Clause::Values;
            }
            "update" if clauses && !matches!(previous, "for" | "do" | "on") => {
                w.break_at(f.base);
                f.clause = Clause::Update;
            }
            "delete" if clauses && previous != "on" => {
                w.break_at(f.base);
                f.clause = Clause::Other;
            }
            "set" if clauses && f.clause == Clause::Update => {
                f.clause = Clause::Set;
                if style.procedural {
                    // `UPDATE t SET` en una línea y las asignaciones debajo,
                    // la primera desplazada lo que ocupa la coma.
                    let base = f.base;
                    w.push(&text, t.spaced);
                    w.break_at(base + 1);
                    continue;
                }
                w.break_at(f.base);
            }
            "inner" | "left" | "right" | "full" | "cross" | "natural" | "join"
                if clauses && (current == "join" || word(i + 1) != "(") =>
            {
                let joins = current == "join" || matches!(word(i + 1), "join" | "outer" | "inner" | "left" | "right" | "full");
                if joins && !pending_prefix {
                    w.break_at(f.indent());
                    f.clause = Clause::Other;
                    // CROSS y NATURAL no llevan ON.
                    if !matches!(current, "cross" | "natural") {
                        f.joins += 1;
                    }
                }
                pending_prefix = joins && current != "join";
            }
            "on" if clauses && word(i + 1) == "conflict" => w.break_at(f.base),
            "on" if clauses && f.joins > 0 => {
                f.joins -= 1;
                w.break_at(f.indent());
                f.clause = Clause::Condition;
            }
            "using" if clauses && f.joins > 0 => f.joins -= 1,
            _ => {}
        }
        w.push(&text, t.spaced);
    }
}

/// Tokens que importan, para comprobar que solo cambian espacios y mayúsculas.
fn meaning(s: &str) -> Vec<String> {
    sql::tokens(s)
        .into_iter()
        .filter(|t| t.0 != Kind::Space)
        .map(|(k, t)| if k == Kind::Keyword { t.to_lowercase() } else { t.trim_end().to_string() })
        .collect()
}

/// Las consultas y funciones se formatean; el resto (CREATE TABLE…) no se toca.
pub fn format(input: &str) -> String {
    let mut tokens = scan(input);
    space_comparisons(&mut tokens);
    let parts: Vec<String> = split(&tokens).into_iter().map(part).collect();
    parts.join("\n\n")
}

/// Una sentencia. Si algo más que el formato cambiara, se deja como estaba.
fn part(tokens: &[Token]) -> String {
    let (body, end) = match tokens.split_last() {
        Some((last, body)) if last.kind == Kind::Semicolon => (body, ";"),
        _ => (tokens, ""),
    };
    // Un comentario tras el `;` anterior no cuenta para decidir.
    let start = body.iter().position(|t| t.kind != Kind::Comment).unwrap_or(body.len());
    let source: String = tokens.iter().flat_map(|t| [t.space, t.text]).collect();
    let text: String = body[start..].iter().flat_map(|t| [t.space, t.text]).collect();
    if let Some(routine) = plpgsql::routine(text.trim()) {
        let comments: String = body[..start].iter().map(|t| format!("{}\n", t.text)).collect();
        return comments + &routine + end;
    }
    let mut w = Writer::default();
    if formattable(&body[start..]) {
        statement(body, &mut w, Style::PLAIN);
    } else {
        for t in body {
            if t.own_line && !w.out.is_empty() && !w.out.ends_with('\n') {
                w.out.push('\n');
            }
            w.push(t.text, t.spaced);
        }
    }
    if !end.is_empty() {
        if w.line.take().is_some() {
            w.out.push('\n');
        }
        w.out.push_str(end);
    }
    let out = w.out.trim().to_string();
    if meaning(&out) == meaning(&source) {
        out
    } else {
        source.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED: &str = "SELECT d.iddoc
,d.folio AS numero
,d.tipodte
,u.cargo
,(u.nombre || ' ' || u.apellido) AS nombre_completo
,c.nombre AS comuna
,r.nombre AS ciudad
FROM doc d
INNER JOIN usuario u
ON d.idusuario = u.idusuario
INNER JOIN comuna c
  LEFT JOIN region r
  ON c.idregion = r.idregion
ON d.idcomuna = c.idcomuna
WHERE u.esadmin
ORDER BY 1 DESC;";

    #[test]
    fn matches_the_requested_layout() {
        let one_line = EXPECTED.replace('\n', " ").replace(" ,", ", ").replace("SELECT", "select").replace("FROM", "from");
        assert_eq!(format(&one_line), EXPECTED);
        assert_eq!(format(EXPECTED), EXPECTED);
    }

    #[test]
    fn one_blank_line_between_statements() {
        assert_eq!(format("select 1;select 2;\n\n\nselect 3"), "SELECT 1;\n\nSELECT 2;\n\nSELECT 3");
        assert_eq!(
            format("select a from t\n-- otra\nselect b from u\ndelete from v where x=1"),
            "SELECT a\nFROM t\n\n-- otra\nSELECT b\nFROM u\n\nDELETE FROM v\nWHERE x = 1"
        );
        // Una sola sentencia escrita en varias líneas no se parte.
        for one in [
            "select 1\nunion all\nselect 2",
            "insert into t (a)\nselect a from u",
            "with x as (\nselect 1)\nselect * from x",
            "select * from t for\nupdate",
            "insert into t values (1) on conflict (a) do\nupdate set a = 2",
        ] {
            assert!(!format(one).contains("\n\n"), "{}", format(one));
        }
    }

    #[test]
    fn view_definitions_as_the_server_writes_them() {
        let ddl = "CREATE OR REPLACE VIEW public.v AS\n SELECT d.id,\n    d.folio\n   FROM doc d\n     JOIN usuario u ON d.u = u.id\n  WHERE u.admin;";
        assert_eq!(
            format(ddl),
            "CREATE OR REPLACE VIEW public.v AS\nSELECT d.id\n,d.folio\nFROM doc d\nJOIN usuario u\nON d.u = u.id\nWHERE u.admin;"
        );
    }

    #[test]
    fn grouped_joins_and_leading_with() {
        assert_eq!(
            format("create view v as with x as (select 1) select * from d join (c left join r on c.r = r.id) on d.c = c.id"),
            "CREATE VIEW v AS\nWITH x AS (\n  SELECT 1\n)\nSELECT *\nFROM d\nJOIN (\n  c\n  LEFT JOIN r\n  ON c.r = r.id\n)\nON d.c = c.id"
        );
    }

    #[test]
    fn subqueries_conditions_and_other_statements() {
        assert_eq!(
            format("select a, (select max(b) from t where t.a = x.a and t.c between 1 and 2) m from x where a::int = 1 or left(b,1) = 'x'"),
            "SELECT a\n,(\n  SELECT max(b)\n  FROM t\n  WHERE t.a = x.a\n  AND t.c BETWEEN 1 AND 2\n) m\nFROM x\nWHERE a::int = 1\nOR left(b,1) = 'x'"
        );
        assert_eq!(
            format("update t set a=1, b = 2 where id=3; -- fin\ninsert into t (a,b) values (1,2), (3,4)"),
            "UPDATE t\nSET a = 1\n,b = 2\nWHERE id = 3;\n\n-- fin\nINSERT INTO t (a,b)\nVALUES (1,2)\n,(3,4)"
        );
        assert_eq!(
            format("select a from t where a<>1 and b>=2 and c@>d and e->>'k'='v' and f!~'x'"),
            "SELECT a\nFROM t\nWHERE a <> 1\nAND b >= 2\nAND c@>d\nAND e->>'k' = 'v'\nAND f!~'x'"
        );
        let table = "create table x (\n  a int,\n  b text\n)";
        assert_eq!(format(table), "create table x (\na int,\nb text\n)");
    }
}
