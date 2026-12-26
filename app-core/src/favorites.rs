//! Consultas guardadas con nombre.
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Favorite {
    pub name: String,
    pub sql: String,
}

pub fn to_json(list: &[Favorite]) -> String {
    // Las contraseñas escritas en el SQL no se guardan.
    let list: Vec<Value> =
        list.iter().map(|f| json!({"name": f.name, "sql": super::sql::redact(&f.sql)})).collect();
    Value::from(list).to_string()
}

pub fn from_json(text: &str) -> Vec<Favorite> {
    let list: Vec<Value> = serde_json::from_str(text).unwrap_or_default();
    list.iter()
        .filter_map(|f| Some(Favorite { name: f["name"].as_str()?.into(), sql: f["sql"].as_str()?.into() }))
        .collect()
}

/// Guarda o sustituye la del mismo nombre, en orden alfabético.
pub fn put(list: &mut Vec<Favorite>, favorite: Favorite) {
    list.retain(|f| f.name != favorite.name);
    list.push(favorite);
    list.sort_by_key(|f| f.name.to_lowercase());
}
