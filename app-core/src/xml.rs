//! XML de una celda: se reconoce, se sangra para leerlo, se colorea y se valida.
use crate::i18n::{fill, tr};
use super::highlight::Paint;
use super::xsd;
use std::path::Path;
use uppsala::{parse_bytes, XmlError, XsdValidator};

/// Máximo de errores que se listan.
const MAX_ERRORS: usize = 50;

/// Resultado de validar, con el texto que se muestra.
#[derive(Debug, Clone, uniffi::Record)]
pub struct XmlCheck {
    pub valid: bool,
    pub message: String,
}

/// Si el texto pretende ser XML, esté bien formado o no.
pub fn looks_like(text: &str) -> bool {
    let mut chars = text.trim_start_matches('\u{feff}').trim().chars();
    chars.next() == Some('<') && chars.next().is_some_and(|c| c.is_alphabetic() || "?!_:".contains(c))
}

fn at(line: usize, column: usize, message: &str) -> String {
    fill(tr("Línea {}, columna {}: {}"), &[&line, &column, &message])
}

fn describe(error: &XmlError) -> String {
    match error {
        XmlError::WellFormedness(e) => at(e.line, e.column, &e.message),
        XmlError::Namespace(e) => at(e.line, e.column, &e.message),
        XmlError::Parse(e) => at(e.line, e.column, &e.message),
        XmlError::Validation(e) => e.message.clone(),
        XmlError::UnexpectedEof => tr("El texto termina antes de tiempo").into(),
        XmlError::XPath(e) => e.message.clone(),
    }
}

/// El XML con `xmlns` en la raíz, si no declara ninguno y el esquema tiene ese
/// elemento en un espacio de nombres. Es lo habitual en un documento sacado de
/// su sobre (por ejemplo, un DTE de un EnvioDTE).
fn with_namespace(text: &str, document: &uppsala::Document, schema: &xsd::Bundle) -> Option<String> {
    let target = schema.target.as_deref()?;
    let root = document.element(document.document_element()?)?;
    let local: &str = &root.name.local_name;
    if root.name.namespace_uri.is_some() || !schema.elements.iter().any(|e| e == local) {
        return None;
    }
    let open = format!("<{local}");
    let at = text.match_indices(&open).map(|(at, _)| at + open.len()).find(|&end| {
        text[end..].starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
    })?;
    let target = target.replace('&', "&amp;").replace('"', "&quot;");
    Some(format!("{} xmlns=\"{target}\"{}", &text[..at], &text[at..]))
}

/// Comprueba que esté bien formado y, si se indica un XSD, que lo cumpla. Lo que
/// el esquema incluye o importa se reúne solo (ver [`xsd::bundle`]).
pub fn check(text: &str, xsd: Option<&Path>) -> XmlCheck {
    let fail = |message: String| XmlCheck { valid: false, message };
    let text = text.trim_start_matches('\u{feff}').trim_end();
    let document = match uppsala::parse(text) {
        Ok(document) => document,
        Err(e) => return fail(fill(tr("El XML no está bien formado.\n{}"), &[&describe(&e)])),
    };
    let Some(path) = xsd else { return XmlCheck { valid: true, message: tr("El XML está bien formado.").into() } };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let unusable = |why: String| fail(fill(tr("No se pudo usar el esquema «{}».\n{}"), &[&name, &why]));
    let bundle = match xsd::bundle(path) {
        Ok(bundle) => bundle,
        Err(e) => return unusable(e),
    };
    let missing: String = bundle.missing.iter().map(|m| fill(tr("\nFalta el archivo {}."), &[&m])).collect();
    let bytes = match std::fs::read(&bundle.main) {
        Ok(bytes) => bytes,
        Err(e) => return unusable(e.to_string()),
    };
    let schema = match parse_bytes(&bytes) {
        Ok(schema) => schema,
        Err(e) => return unusable(describe(&e)),
    };
    let validator = match XsdValidator::from_schema_with_base_path(&schema, Some(&bundle.main)) {
        Ok(validator) => validator,
        Err(e) => return unusable(format!("{}{missing}", describe(&e))),
    };
    let adjusted = with_namespace(text, &document, &bundle);
    let mut note = String::new();
    let document = match adjusted.as_deref().map(uppsala::parse) {
        Some(Ok(adjusted)) => {
            let target = bundle.target.as_deref().unwrap_or_default();
            note = fill(tr("\nEl XML no declara el espacio de nombres; se validó como si tuviera «{}»."), &[&target]);
            adjusted
        }
        _ => document,
    };
    note += &missing;
    let errors = validator.validate(&document);
    if errors.is_empty() {
        let message = fill(tr("Correcto: el XML cumple el esquema «{}».{}"), &[&name, &note]);
        return XmlCheck { valid: true, message };
    }
    let mut lines: Vec<String> = errors
        .iter()
        .take(MAX_ERRORS)
        .map(|e| match (e.line, e.column) {
            (Some(line), Some(column)) => at(line, column, &e.message),
            _ => e.message.clone(),
        })
        .collect();
    if errors.len() > MAX_ERRORS {
        lines.push(fill(tr("… y {} más"), &[&(errors.len() - MAX_ERRORS)]));
    }
    let count = match errors.len() {
        1 => "1 error".into(),
        n => fill(tr("{} errores"), &[&n]),
    };
    fail(fill(tr("No cumple el esquema «{}»: {}.{}\n{}"), &[&name, &count, &note, &lines.join("\n")]))
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Start,
    End,
    /// `<a/>`
    Empty,
    Text,
    /// Comentarios, instrucciones y `<!DOCTYPE>`.
    Aside,
    Cdata,
}

/// Longitud de lo que termina en `end`, incluido.
fn until(text: &str, end: &str) -> Option<usize> {
    text.find(end).map(|at| at + end.len())
}

/// Longitud de una etiqueta: el primer `>` que no esté entre comillas.
fn tag_len(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in text.char_indices().skip(1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(at + 1),
            None if c == '<' => return None,
            None => {}
        }
    }
    None
}

fn name(tag: &str) -> &str {
    let body = tag.trim_start_matches(['<', '/']);
    let end = body.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(body.len());
    &body[..end]
}

fn tokens(mut text: &str) -> Option<Vec<(Kind, &str)>> {
    let mut out = Vec::new();
    while !text.is_empty() {
        let (kind, len) = if text.starts_with("<!--") {
            (Kind::Aside, until(text, "-->")?)
        } else if text.starts_with("<![CDATA[") {
            (Kind::Cdata, until(text, "]]>")?)
        } else if text.starts_with("<?") {
            (Kind::Aside, until(text, "?>")?)
        } else if text.starts_with("<!") {
            // Un DOCTYPE puede llevar declaraciones entre corchetes.
            let close = text.find('>')?;
            let len = match text.find('[').filter(|&open| open < close) {
                Some(_) => until(text, "]>")?,
                None => close + 1,
            };
            (Kind::Aside, len)
        } else if let Some(body) = text.strip_prefix('<') {
            let len = tag_len(text)?;
            let first = body.chars().next()?;
            let kind = if first == '/' {
                Kind::End
            } else if !(first.is_alphabetic() || first == '_' || first == ':') {
                return None;
            } else if text[..len].ends_with("/>") {
                Kind::Empty
            } else {
                Kind::Start
            };
            (kind, len)
        } else {
            (Kind::Text, text.find('<').unwrap_or(text.len()))
        };
        out.push((kind, &text[..len]));
        text = &text[len..];
    }
    Some(out)
}

/// El XML con sangría, o `None` si el texto no es XML bien formado.
pub fn pretty(text: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if !text.starts_with('<') {
        return None;
    }
    let tokens = tokens(text)?;
    // Las etiquetas deben cerrar en orden y fuera de ellas no puede haber texto.
    let mut open = Vec::new();
    let mut elements = 0;
    for &(kind, part) in &tokens {
        match kind {
            Kind::Start => {
                open.push(name(part));
                elements += 1;
            }
            Kind::Empty => elements += 1,
            Kind::End if open.pop() != Some(name(part)) => return None,
            Kind::Text | Kind::Cdata if open.is_empty() && !part.trim().is_empty() => return None,
            _ => {}
        }
    }
    if elements == 0 || !open.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    // Lo último escrito, sin contar los espacios entre etiquetas.
    let mut last = None;
    for (i, &(kind, part)) in tokens.iter().enumerate() {
        if kind == Kind::Text && part.trim().is_empty() {
            // Se conserva solo si es todo el contenido de un elemento.
            if last == Some(Kind::Start) && tokens.get(i + 1).is_some_and(|t| t.0 == Kind::End) {
                out.push_str(part);
                last = Some(Kind::Text);
            }
            continue;
        }
        if kind == Kind::End {
            depth = depth.saturating_sub(1);
        }
        // Junto a texto no se añade nada: cambiaría lo que dice.
        let inline = matches!(kind, Kind::Text | Kind::Cdata)
            || matches!(last, Some(Kind::Text | Kind::Cdata))
            || (kind == Kind::End && last == Some(Kind::Start));
        if !inline && !out.is_empty() {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", depth.min(40)));
        }
        out.push_str(part);
        if kind == Kind::Start {
            depth += 1;
        }
        last = Some(kind);
    }
    Some(out)
}

fn paint_tag<'a>(tag: &'a str, out: &mut Vec<(Paint, &'a str)>) {
    let open = if tag.starts_with("</") { 2 } else { 1 };
    let head = open + name(tag).len();
    let close = if tag.ends_with("/>") { 2 } else { 1 };
    out.push((Paint::Keyword, &tag[..head]));
    let mut rest = &tag[head..tag.len() - close];
    while let Some(first) = rest.chars().next() {
        let (paint, len) = match first {
            '"' | '\'' => (Paint::Str, rest[1..].find(first).map_or(rest.len(), |at| at + 2)),
            '=' => (Paint::Operator, 1),
            c if c.is_whitespace() => (Paint::Plain, rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len())),
            _ => {
                let end = rest.find(|c: char| c.is_whitespace() || "=\"'".contains(c));
                (Paint::Type, end.unwrap_or(rest.len()))
            }
        };
        out.push((paint, &rest[..len]));
        rest = &rest[len..];
    }
    out.push((Paint::Keyword, &tag[tag.len() - close..]));
}

/// Trozos con su color; juntos dan el mismo texto.
pub fn paint(text: &str) -> Vec<(Paint, &str)> {
    let Some(tokens) = tokens(text) else { return vec![(Paint::Plain, text)] };
    let mut out = Vec::new();
    for (kind, part) in tokens {
        match kind {
            Kind::Start | Kind::End | Kind::Empty => paint_tag(part, &mut out),
            Kind::Aside => out.push((Paint::Comment, part)),
            Kind::Cdata => out.push((Paint::Function, part)),
            Kind::Text => {
                // Las entidades (`&amp;`) se distinguen del texto.
                let mut rest = part;
                while let Some(at) = rest.find('&') {
                    let Some(len) = rest[at..].find(';').map(|end| end + 1).filter(|&len| len <= 12) else { break };
                    out.push((Paint::Plain, &rest[..at]));
                    out.push((Paint::Number, &rest[at..at + len]));
                    rest = &rest[at + len..];
                }
                out.push((Paint::Plain, rest));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indents_without_touching_the_text() {
        let xml = "<?xml version=\"1.0\"?><a x=\"1>2\"><!-- n --><b>uno &amp; dos</b><c/><d></d><p>mi <i>y</i> fin</p></a>";
        let expected = "<?xml version=\"1.0\"?>\n<a x=\"1>2\">\n  <!-- n -->\n  <b>uno &amp; dos</b>\n  <c/>\n  <d></d>\n  <p>mi <i>y</i> fin</p>\n</a>";
        assert_eq!(pretty(xml).as_deref(), Some(expected));
        // Sangrar lo ya sangrado no cambia nada.
        assert_eq!(pretty(expected).as_deref(), Some(expected));
    }

    #[test]
    fn rejects_what_is_not_xml() {
        for text in ["hola", "<a>", "<a></b>", "< 3", "<1>x</1>", "<a></a> y más", "{\"a\": \"<b/>\"}", "<br>texto", "<a x=\"", ""] {
            assert_eq!(pretty(text), None, "{text}");
        }
    }

    #[test]
    fn checks_form_and_schema() {
        assert!(check("<a><b/></a>", None).valid);
        let broken = check("<a>\n<b></a>", None);
        assert!(!broken.valid && broken.message.contains("Línea 2"), "{}", broken.message);

        let dir = std::env::temp_dir().join(format!("sqlmanager-xsd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let xsd = dir.join("a.xsd");
        std::fs::write(
            &xsd,
            "<?xml version='1.0' encoding='ISO-8859-1'?><xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'>\
             <xs:include schemaLocation='tipos.xsd'/><xs:element name='total' type='importe'/></xs:schema>",
        )
        .unwrap();
        std::fs::write(
            dir.join("tipos.xsd"),
            "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'><xs:simpleType name='importe'>\
             <xs:restriction base='xs:decimal'/></xs:simpleType></xs:schema>",
        )
        .unwrap();
        let good = check("<total>10.50</total>", Some(&xsd));
        let bad = check("<total>diez</total>", Some(&xsd));
        let missing = check("<total>1</total>", Some(&dir.join("no.xsd")));
        let not_schema = check("<total>1</total>", Some(&dir.join("tipos.xsd")));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(good.valid, "{}", good.message);
        assert!(!bad.valid && bad.message.contains("1 error"), "{}", bad.message);
        assert!(!missing.valid && missing.message.starts_with("No se pudo usar"));
        assert!(!not_schema.valid, "{}", not_schema.message);
    }

    #[test]
    fn gathers_referenced_schemas() {
        let dir = std::env::temp_dir().join(format!("sqlmanager-juego-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("principal")).unwrap();
        std::fs::create_dir_all(dir.join("comunes")).unwrap();
        let main = dir.join("principal/doc.xsd");
        let xs = "xmlns:xs='http://www.w3.org/2001/XMLSchema'";
        // Uno en otra carpeta, en ISO-8859-1; otro pedido por internet y uno que falta.
        std::fs::write(
            &main,
            format!(
                "<xs:schema {xs} xmlns='urn:d' targetNamespace='urn:d' elementFormDefault='qualified'>\
                 <xs:include schemaLocation='../comunes/tipos.xsd'/>\
                 <xs:import namespace='urn:f' schemaLocation='https://ejemplo.invalid/x/firma.xsd'/>\
                 <xs:import namespace='urn:n' schemaLocation='nada.xsd'/>\
                 <xs:element name='doc'><xs:complexType><xs:sequence><xs:element name='razon' type='Razon'/>\
                 </xs:sequence></xs:complexType></xs:element></xs:schema>"
            ),
        )
        .unwrap();
        let mut types = format!(
            "<?xml version='1.0' encoding='ISO-8859-1'?><xs:schema {xs} targetNamespace='urn:d'><!-- Raz?n -->\
             <xs:simpleType name='Razon'><xs:restriction base='xs:string'><xs:maxLength value='5'/>\
             </xs:restriction></xs:simpleType></xs:schema>"
        )
        .into_bytes();
        let accent = types.iter().position(|&b| b == b'?' ).and_then(|first| {
            types[first + 1..].windows(5).position(|w| w == b"Raz?n").map(|p| first + 1 + p + 3)
        });
        types[accent.unwrap()] = 0xF3;
        std::fs::write(dir.join("comunes/tipos.xsd"), types).unwrap();
        std::fs::write(dir.join("principal/firma.xsd"), format!("<xs:schema {xs} targetNamespace='urn:f'/>")).unwrap();

        let good = check("<doc xmlns='urn:d'><razon>abc</razon></doc>", Some(&main));
        let long = check("<doc xmlns='urn:d'><razon>abcdefgh</razon></doc>", Some(&main));
        let bare = check("<doc><razon>abc</razon></doc>", Some(&main));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(good.valid, "{}", good.message);
        assert!(good.message.contains("Falta el archivo «nada.xsd», que pide «doc.xsd»"), "{}", good.message);
        assert!(!good.message.contains("firma"), "{}", good.message);
        assert!(!long.valid, "{}", long.message);
        assert!(bare.valid && bare.message.contains("espacio de nombres"), "{}", bare.message);
    }

    #[test]
    fn colors_cover_the_whole_text() {
        let xml = "<a id='7' ñ = \"é\">x &lt; y<![CDATA[<z>]]></a>";
        let parts = paint(xml);
        assert_eq!(parts.iter().map(|p| p.1).collect::<String>(), xml);
        let of = |word: &str| parts.iter().find(|p| p.1 == word).map(|p| p.0);
        assert_eq!(of("<a"), Some(Paint::Keyword));
        assert_eq!(of("id"), Some(Paint::Type));
        assert_eq!(of("'7'"), Some(Paint::Str));
        assert_eq!(of("&lt;"), Some(Paint::Number));
    }
}
