//! Formato de `CREATE FUNCTION`: un argumento por línea, `$body$`, `LANGUAGE`
//! al final y el cuerpo PL/pgSQL sangrado por bloques. Solo cambian espacios,
//! mayúsculas y la escritura de `character varying`.
use super::format::{self, Style, Token, Writer};
use super::sql::{self, Kind, TYPES};

/// Palabras que empiezan una cláusula de la cabecera después de `RETURNS`.
const ATTRIBUTES: &[&str] = &[
    "language", "as", "immutable", "stable", "volatile", "strict", "security", "cost", "rows", "parallel", "window",
    "leakproof", "not", "called", "set", "support", "transform", "external", "returns",
];

#[derive(Clone, Copy, PartialEq)]
enum Block {
    Plain,
    /// `CASE` y `EXCEPTION`: sus `WHEN` van dentro y las sentencias más adentro.
    Choice,
}

fn lower(t: &Token) -> String {
    t.text.to_lowercase()
}

/// Índice donde termina lo que empieza en `from`: la primera `stop` fuera de
/// paréntesis y de expresiones `CASE`.
fn until(tokens: &[Token], from: usize, stop: &str) -> usize {
    let (mut depth, mut cases) = (0, 0);
    for (i, t) in tokens.iter().enumerate().skip(from) {
        let word = lower(t);
        if depth == 0 && cases == 0 && word == stop && i > from {
            return i;
        }
        match word.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            // El de `END CASE` no abre nada.
            "case" if i == 0 || lower(&tokens[i - 1]) != "end" => cases += 1,
            "end" if cases > 0 => cases -= 1,
            _ => {}
        }
    }
    tokens.len().saturating_sub(1)
}

fn line(w: &mut Writer, indent: usize, blank: bool) {
    if blank && !w.out.is_empty() {
        w.out.truncate(w.out.trim_end().len());
        w.out.push_str("\n\n");
    }
    w.break_at(indent);
}

/// Declaraciones de `DECLARE`, con los tipos alineados.
fn declarations(tokens: &[Token], mut i: usize, indent: usize, w: &mut Writer) -> usize {
    let mut found = Vec::new();
    while i < tokens.len() && lower(&tokens[i]) != "begin" {
        let end = if tokens[i].kind == Kind::Comment { i } else { until(tokens, i, ";") };
        found.push(&tokens[i..=end]);
        i = end + 1;
    }
    let name = |d: &[Token]| if d[0].kind == Kind::Comment { 0 } else { d[0].text.chars().count() };
    let width = found.iter().map(|d| name(d)).max().unwrap_or(0);
    for d in found {
        line(w, indent, d[0].blank());
        if d[0].kind == Kind::Comment {
            w.push(d[0].text, false);
            continue;
        }
        w.push(d[0].text, false);
        w.out.push_str(&" ".repeat(width - name(d) + 1));
        let mut in_type = true;
        for (n, t) in d.iter().enumerate().skip(1) {
            let word = lower(t);
            in_type &= !matches!(word.as_str(), ":" | "=" | "default");
            let shout = t.kind == Kind::Keyword
                || matches!(word.as_str(), "constant" | "record" | "cursor" | "true" | "false")
                || in_type && (TYPES.contains(&word.as_str()) || matches!(word.as_str(), "with" | "without" | "time" | "zone"));
            let text = if shout && d[n - 1].text != "." { t.text.to_uppercase() } else { t.text.to_string() };
            w.push(&text, n == 1 || t.spaced);
        }
    }
    i
}

fn body_text(body: &str) -> String {
    let mut tokens = format::scan(body);
    format::space_comparisons(&mut tokens);
    let mut w = Writer::default();
    // (tipo, sangría de su apertura, sangría de sus sentencias)
    let mut stack: Vec<(Block, usize, usize)> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let current = stack.last().map_or(0, |b| b.2);
        let (kind, opened) = stack.last().map_or((Block::Plain, 0), |b| (b.0, b.1));
        if t.kind == Kind::Comment {
            if t.own_line {
                line(&mut w, current, t.blank());
            }
            w.push(t.text, t.spaced);
            if t.text.starts_with("--") {
                w.break_at(current);
            }
            i += 1;
            continue;
        }
        let word = lower(t);
        let next = tokens.get(i + 1).map(lower).unwrap_or_default();
        // Escribe desde aquí hasta `end` como una línea lógica en `indent`.
        let unit = |w: &mut Writer, end: usize, indent: usize, query: bool| {
            line(w, indent, tokens[i].blank());
            format::statement(&tokens[i..=end], w, Style { base: indent, query, procedural: true });
        };
        i = 1 + match word.as_str() {
            "declare" => {
                line(&mut w, current, t.blank());
                w.push("DECLARE", false);
                declarations(&tokens, i + 1, current + 2, &mut w) - 1
            }
            "begin" => {
                unit(&mut w, i, current, false);
                stack.push((Block::Plain, current, current + 2));
                i
            }
            "exception" if !stack.is_empty() => {
                unit(&mut w, i, opened, false);
                if let Some(top) = stack.last_mut() {
                    (top.0, top.2) = (Block::Choice, opened + 4);
                }
                i
            }
            "when" if kind == Block::Choice => {
                let end = until(&tokens, i, "then");
                unit(&mut w, end, opened + 2, false);
                if let Some(top) = stack.last_mut() {
                    top.2 = opened + 4;
                }
                end
            }
            "end" => {
                let end = until(&tokens, i, ";");
                stack.pop();
                unit(&mut w, end, opened, false);
                end
            }
            "if" => {
                let end = until(&tokens, i, "then");
                unit(&mut w, end, current, false);
                stack.push((Block::Plain, current, current + 2));
                end
            }
            "elsif" | "elseif" => {
                let end = until(&tokens, i, "then");
                unit(&mut w, end, opened, false);
                end
            }
            "else" => {
                unit(&mut w, i, if kind == Block::Choice { opened + 2 } else { opened }, false);
                if let Some(top) = stack.last_mut() {
                    top.2 = if kind == Block::Choice { opened + 4 } else { opened + 2 };
                }
                i
            }
            "case" => {
                // Lo que va entre `CASE` y el primer `WHEN`.
                let end = if next == "when" { i } else { until(&tokens, i + 1, "when").saturating_sub(1) };
                unit(&mut w, end, current, false);
                stack.push((Block::Choice, current, current + 4));
                end
            }
            "loop" | "for" | "while" | "foreach" => {
                let end = if word == "loop" { i } else { until(&tokens, i, "loop") };
                unit(&mut w, end, current, false);
                stack.push((Block::Plain, current, current + 2));
                end
            }
            "<" if next == "<" => {
                let end = (until(&tokens, i, ">") + 1).min(tokens.len() - 1);
                line(&mut w, current, t.blank());
                for (n, part) in tokens[i..=end].iter().enumerate() {
                    w.push(part.text, n > 0 && part.spaced);
                }
                end
            }
            _ => {
                let end = until(&tokens, i, ";");
                let query = matches!(word.as_str(), "select" | "insert" | "update" | "delete" | "with")
                    || word == "return" && next == "query";
                unit(&mut w, end, current, query);
                end
            }
        };
    }
    format::types(w.out.trim())
}

/// Parte por las comas que no están entre paréntesis.
fn split_list<'a, 'b>(tokens: &'a [Token<'b>]) -> Vec<&'a [Token<'b>]> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, t) in tokens.iter().enumerate() {
        match t.text {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "," if depth == 0 => {
                out.push(&tokens[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < tokens.len() {
        out.push(&tokens[start..]);
    }
    out
}

/// Un argumento o columna de `RETURNS TABLE`: el nombre tal cual y el tipo en mayúsculas.
fn argument(tokens: &[Token]) -> String {
    let mode = |w: &str| matches!(w, "in" | "out" | "inout" | "variadic");
    let first = usize::from(tokens.first().is_some_and(|t| mode(&lower(t))));
    // Un solo elemento es un tipo sin nombre.
    let named = tokens.len() > first + 1;
    let mut out = String::new();
    let mut in_type = true;
    for (i, t) in tokens.iter().enumerate() {
        let word = lower(t);
        in_type &= !matches!(word.as_str(), "default" | "=");
        let is_type = in_type
            && (i > first || !named)
            && (TYPES.contains(&word.as_str()) || matches!(word.as_str(), "with" | "without" | "time" | "zone"));
        if i > 0 && t.spaced {
            out.push(' ');
        }
        if i < first || word == "default" || is_type {
            out += &t.text.to_uppercase();
        } else {
            out += t.text;
        }
    }
    format::types(&out)
}

fn list(items: &[&[Token]]) -> String {
    if items.is_empty() {
        return "()".into();
    }
    let lines: Vec<String> = items.iter().map(|a| argument(a)).collect();
    format!("(\n {}\n)", lines.join("\n,"))
}

fn joined(tokens: &[Token]) -> String {
    tokens
        .iter()
        .enumerate()
        .map(|(i, t)| if i > 0 && t.spaced { format!(" {}", t.text) } else { t.text.to_string() })
        .collect()
}

/// Posición del paréntesis que cierra al que está en `open`.
fn closing(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    tokens.iter().enumerate().skip(open).find_map(|(i, t)| {
        match t.text {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(i)
    })
}

/// Lo que importa del cuerpo, para comprobar que no cambió nada más que el formato.
fn meaning(s: &str) -> Vec<String> {
    let words: Vec<String> = sql::tokens(s)
        .into_iter()
        .filter(|t| t.0 != Kind::Space)
        .map(|(k, t)| match k {
            Kind::Str | Kind::Ident => t.to_string(),
            _ => t.trim_end().to_lowercase(),
        })
        .collect();
    let mut out: Vec<String> = Vec::new();
    for w in words {
        if w == "varying" && out.last().is_some_and(|l| l == "character") {
            out.pop();
            out.push("varchar".into());
        } else {
            out.push(w);
        }
    }
    out
}

/// `None` si no es una definición que se sepa reescribir.
pub fn routine(text: &str) -> Option<String> {
    let tokens = format::scan(text);
    let words: Vec<String> = tokens.iter().map(lower).collect();
    if words.first()? != "create" || tokens.iter().any(|t| t.kind == Kind::Comment) {
        return None;
    }
    let what = words.iter().position(|w| w == "function" || w == "procedure")?;
    if what > 3 {
        return None;
    }
    let open = (what + 1..tokens.len()).find(|&i| tokens[i].text == "(")?;
    let close = closing(&tokens, open)?;
    let mut out = format!(
        "{} {} {}",
        words[..=what].join(" ").to_uppercase(),
        joined(&tokens[what + 1..open]),
        list(&split_list(&tokens[open + 1..close])),
    );

    let (mut returns, mut body, mut attributes, mut language) = (None, None, Vec::new(), String::new());
    let mut i = close + 1;
    while i < tokens.len() {
        let null_input = words[i] == "returns" && words.get(i + 1).is_some_and(|w| w == "null");
        if words[i] == "returns" && !null_input && returns.is_none() {
            if words.get(i + 1)? == "table" {
                let end = closing(&tokens, i + 2)?;
                returns = Some(format!("RETURNS TABLE {}", list(&split_list(&tokens[i + 3..end]))));
                i = end + 1;
                continue;
            }
            let end = (i + 1..tokens.len())
                .find(|&j| ATTRIBUTES.contains(&words[j].as_str()) && words[j] != "set" && words[j] != "rows")
                .unwrap_or(tokens.len());
            let set = words.get(i + 1)? == "setof";
            let kind = &tokens[i + 1 + usize::from(set)..end];
            // Sin nombre: todo es el tipo.
            let shout: Vec<String> = kind
                .iter()
                .map(|t| {
                    let word = lower(t);
                    let known = TYPES.contains(&word.as_str())
                        || matches!(word.as_str(), "trigger" | "event_trigger" | "with" | "without" | "time" | "zone");
                    let text = if known { t.text.to_uppercase() } else { t.text.to_string() };
                    if t.spaced { format!(" {text}") } else { text }
                })
                .collect();
            let set = if set { "SETOF " } else { "" };
            returns = Some(format!("RETURNS {set}{}", format::types(shout.concat().trim())));
            i = end;
            continue;
        }
        if words[i] == "as" && tokens.get(i + 1)?.kind == Kind::Str {
            body = Some(tokens[i + 1].text);
            i += 2;
            // `AS 'objeto', 'símbolo'` de las funciones en C no se toca.
            if tokens.get(i).is_some_and(|t| t.text == ",") {
                return None;
            }
            continue;
        }
        if words[i] == "language" {
            language = tokens.get(i + 1)?.text.trim_matches('\'').to_lowercase();
            i += 2;
            continue;
        }
        // El resto de atributos, cada uno en su línea como venían.
        if attributes.is_empty() || tokens[i].own_line {
            attributes.push(tokens[i].text.to_string());
        } else if let Some(last) = attributes.last_mut() {
            if tokens[i].spaced {
                last.push(' ');
            }
            *last += tokens[i].text;
        }
        i += 1;
    }
    let body = body?;
    if let Some(returns) = returns {
        out += "\n";
        out += &returns;
    }
    let (tag, inner) = match body.strip_prefix('$').and_then(|r| r.find('$')) {
        Some(end) => {
            let tag = &body[..end + 2];
            (tag, body[tag.len()..].strip_suffix(tag)?)
        }
        // Entre comillas simples se deja como está.
        None => ("", body),
    };
    let formatted = match language.as_str() {
        "plpgsql" if !tag.is_empty() => Some(body_text(inner)),
        "sql" if !tag.is_empty() => Some(format::types(&format::format(inner))),
        _ => None,
    };
    match formatted.filter(|f| meaning(f) == meaning(inner)) {
        Some(f) => {
            let tag = if f.contains("$body$") { tag } else { "$body$" };
            out += &format!("\nAS\n{tag}\n{f}\n{tag}");
        }
        None => out += &format!("\nAS\n{body}"),
    }
    out += &format!("\nLANGUAGE {language}");
    for a in attributes {
        out += "\n";
        out += &a;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::format::format;

    const EXPECTED: &str = "CREATE OR REPLACE FUNCTION public.fn_auth_u (
 _ids VARCHAR
,_estado BOOLEAN
,_motivo VARCHAR
,_idusuario VARCHAR
)
RETURNS BOOLEAN
AS
$body$
DECLARE
  __idusuario INTEGER;
  __esadmin   BOOLEAN;
BEGIN
  SELECT INTO __idusuario, __esadmin u.idusuario, u.esadmin
  FROM usuario u
  WHERE u.email = _idusuario;
  IF (__idusuario IS NULL) THEN
    RAISE EXCEPTION 'Su sesión ha expirado.';
  ELSIF NOT (__esadmin) THEN
    RAISE EXCEPTION 'Su usuario no posee los privilegios necesarios para esta acción.';
  END IF;

  UPDATE auth SET
   idautoriza = __idusuario
  ,estado = _estado
  ,motivo = _motivo
  WHERE idauth = ANY (string_to_array (_ids, ',')::INTEGER []);
  RETURN TRUE;
END;
$body$
LANGUAGE plpgsql;";

    #[test]
    fn formats_a_function_like_the_example() {
        // Tal como la entrega el servidor, con el cuerpo en desorden.
        let server = "CREATE OR REPLACE FUNCTION public.fn_auth_u(_ids character varying, _estado boolean, _motivo character varying, _idusuario character varying)\n RETURNS boolean\n LANGUAGE plpgsql\nAS $function$\ndeclare __idusuario integer; __esadmin boolean;\nbegin select into __idusuario, __esadmin u.idusuario, u.esadmin from usuario u where u.email=_idusuario;\nif (__idusuario is null) then raise exception 'Su sesión ha expirado.'; elsif not (__esadmin) then\nraise exception 'Su usuario no posee los privilegios necesarios para esta acción.'; end if;\n\nupdate auth set idautoriza = __idusuario, estado = _estado, motivo = _motivo where idauth = ANY (string_to_array (_ids, ',')::integer []);\n      return true;\nend;\n$function$\n;";
        assert_eq!(format(server), EXPECTED);
        assert_eq!(format(EXPECTED), EXPECTED);
    }

    #[test]
    fn loops_cases_comments_and_other_languages() {
        let f = "create function f(a int) returns table(id integer, n character varying(10)) language plpgsql stable as $$\nbegin\n-- uno\nfor r in select * from t loop\ncase r.x when 1 then null; else perform g(a,\nb); end case;\nend loop;\nreturn query select t.id, t.n from t;\nexception when others then raise notice 'x'; end $$";
        let out = format(f);
        assert_eq!(
            out,
            "CREATE FUNCTION f (\n a INT\n)\nRETURNS TABLE (\n id INTEGER\n,n VARCHAR(10)\n)\nAS\n$body$\nBEGIN\n  -- uno\n  FOR r IN SELECT * FROM t LOOP\n    CASE r.x\n      WHEN 1 THEN\n        NULL;\n      ELSE\n        PERFORM g(a,\n          b);\n    END CASE;\n  END LOOP;\n  RETURN QUERY\n  SELECT t.id\n  ,t.n\n  FROM t;\nEXCEPTION\n  WHEN others THEN\n    RAISE NOTICE 'x';\nEND\n$body$\nLANGUAGE plpgsql\nstable"
        );
        assert_eq!(format(&out), out);
        let python = "create function p() returns int language plpython3u as $$\nif True:\n    return 1\n$$";
        assert!(format(python).contains("\nif True:\n    return 1\n"), "{}", format(python));
    }
}
