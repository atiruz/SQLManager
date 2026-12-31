//! Reúne un esquema XSD con todo lo que incluye o importa. Los archivos se
//! buscan en el equipo (nunca en internet) y se copian en UTF-8 a una carpeta
//! temporal, que es de donde los lee la librería de validación.
use crate::i18n::{fill, tr};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const MAX_FILES: usize = 200;

pub struct Bundle {
    dir: PathBuf,
    /// El esquema elegido, ya en la carpeta temporal.
    pub main: PathBuf,
    pub target: Option<String>,
    /// Elementos globales de todos los esquemas del mismo espacio de nombres.
    pub elements: Vec<String>,
    /// Archivos pedidos que no se encontraron, con quién los pide.
    pub missing: Vec<String>,
}

impl Drop for Bundle {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// UTF-8, UTF-16 o, como suelen venir los antiguos, ISO-8859-1.
fn decode(bytes: &[u8]) -> String {
    let utf16 = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xFF, 0xFE, ..] => utf16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => utf16(u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_string(),
            Err(_) => bytes.iter().map(|&b| b as char).collect(),
        },
    };
    // La declaración de codificación ya no vale.
    match text.strip_prefix("<?xml").and_then(|rest| rest.split_once("?>")) {
        Some((_, body)) => format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{body}"),
        None => text,
    }
}

/// Cambia el valor de cada `schemaLocation` que esté en `names`.
fn rewrite(text: &str, names: &HashMap<String, String>) -> String {
    const ATTRIBUTE: &str = "schemaLocation";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(ATTRIBUTE) {
        let (head, tail) = rest.split_at(at + ATTRIBUTE.len());
        out.push_str(head);
        rest = tail;
        let Some(value) = tail.trim_start().strip_prefix('=').map(str::trim_start) else { continue };
        let Some(quote) = value.chars().next().filter(|&c| c == '"' || c == '\'') else { continue };
        let Some((old, after)) = value[1..].split_once(quote) else { continue };
        let Some(new) = names.get(old) else { continue };
        out.push('=');
        out.push(quote);
        out.push_str(new);
        out.push(quote);
        rest = after;
    }
    out.push_str(rest);
    out
}

fn find_below(dir: &Path, name: &str, depth: u8) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    let mut folders: Vec<PathBuf> =
        std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(100).collect();
    folders.sort();
    folders.iter().find_map(|f| find_below(f, name, depth - 1))
}

/// La ruta tal cual y, si no está (o es una dirección de internet), un archivo
/// del mismo nombre junto a quien lo pide o en la carpeta del esquema elegido.
fn locate(location: &str, from: &Path, root: &Path) -> Option<PathBuf> {
    let name = file_name(location);
    let schema = |p: &PathBuf| {
        p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xsd") || e.eq_ignore_ascii_case("xml")) && p.is_file()
    };
    let direct = (!location.contains("://")).then(|| from.join(location)).filter(schema);
    direct.or_else(|| [from.join(name), root.join(name)].into_iter().find(schema)).or_else(|| {
        find_below(root, name, 3).filter(schema)
    })
}

fn file_name(location: &str) -> &str {
    location.rsplit(['/', '\\']).next().unwrap_or(location)
}

pub fn bundle(main: &Path) -> Result<Bundle, String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("sqlmanager-esquema-{}-{count}-{stamp}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let mut out = Bundle { dir, main: PathBuf::new(), target: None, elements: Vec::new(), missing: Vec::new() };

    let main = main.canonicalize().map_err(|e| e.to_string())?;
    let root = main.parent().unwrap_or(Path::new(".")).to_path_buf();
    let copy_name = |i: usize, p: &Path| format!("{i}_{}", p.file_name().unwrap_or_default().to_string_lossy());
    out.main = out.dir.join(copy_name(0, &main));
    let mut files = vec![main.clone()];
    let mut seen = HashMap::from([(main, 0)]);
    let mut next = 0;
    while next < files.len() {
        let path = files[next].clone();
        let shown = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).map_err(|e| format!("{shown}: {e}"))?;
        let text = decode(&bytes);
        let document = uppsala::parse(&text).map_err(|e| format!("{shown}: {e}"))?;
        let schema = document.document_element().ok_or_else(|| fill(tr("{}: está vacío"), &[&shown]))?;
        let attribute = |node, name: &str| {
            document.element(node).and_then(|e| e.attributes.iter().find(|a| a.name.local_name == name))
        };
        let namespace = attribute(schema, "targetNamespace").map(|a| a.value.to_string());
        if next == 0 {
            out.target = namespace.clone();
        }
        let mut names = HashMap::new();
        for child in document.children_iter(schema) {
            let Some(element) = document.element(child) else { continue };
            let kind: &str = &element.name.local_name;
            if kind == "element" && (namespace.is_none() || namespace == out.target) {
                out.elements.extend(attribute(child, "name").map(|a| a.value.to_string()));
            }
            if !matches!(kind, "include" | "import" | "redefine" | "override") {
                continue;
            }
            let Some(location) = attribute(child, "schemaLocation").map(|a| a.value.to_string()) else { continue };
            let from = path.parent().unwrap_or(&root);
            let found = locate(&location, from, &root).and_then(|p| p.canonicalize().ok());
            let name = match found {
                Some(found) => {
                    let index = *seen.entry(found.clone()).or_insert_with(|| {
                        files.push(found.clone());
                        files.len() - 1
                    });
                    copy_name(index, &found)
                }
                None => {
                    out.missing.push(fill(tr("«{}», que pide «{}»"), &[&file_name(&location), &shown]));
                    // Un nombre que no existe: la librería lo pasa por alto.
                    format!("falta_{}", file_name(&location))
                }
            };
            names.insert(location, name);
        }
        if files.len() > MAX_FILES {
            return Err(fill(tr("El esquema reúne más de {} archivos"), &[&MAX_FILES]));
        }
        std::fs::write(out.dir.join(copy_name(next, &path)), rewrite(&text, &names))
            .map_err(|e| format!("{shown}: {e}"))?;
        next += 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_only_known_locations() {
        let names = HashMap::from([("../a b.xsd".to_string(), "1_a b.xsd".to_string())]);
        let text = "<i schemaLocation = '../a b.xsd'/><j xsi:schemaLocation=\"urn x.xsd\"/> schemaLocation";
        assert_eq!(
            rewrite(text, &names),
            "<i schemaLocation='1_a b.xsd'/><j xsi:schemaLocation=\"urn x.xsd\"/> schemaLocation"
        );
    }

    #[test]
    fn decodes_latin1() {
        let text = decode(b"<?xml version='1.0' encoding='ISO-8859-1'?><a>a\xf1o</a>");
        assert_eq!(text, "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>año</a>");
    }
}
