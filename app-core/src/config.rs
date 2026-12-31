//! Exportar e importar la configuración, y migrar la de la aplicación anterior
//! (archivo `.reg`). Las contraseñas nunca se escriben ni se leen.
use crate::i18n::{fill, tr};
use super::favorites::{self, Favorite};
use super::store::{Profile, Store};
use super::templates::{self, Templates};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

const FORMAT: &str = "PgManagerRT";
/// Preferencias que viajan en el archivo.
const SETTINGS: [&str; 4] = ["theme", "results_in_tab", "keep_results", "colors"];

#[derive(Debug, Default, PartialEq)]
pub struct Config {
    pub connections: Vec<Profile>,
    pub templates: Option<Templates>,
    pub favorites: Vec<Favorite>,
    pub queries: Vec<Query>,
    pub windows: Vec<Window>,
    pub settings: BTreeMap<String, String>,
    /// Lo que no se pudo trasladar.
    pub notes: Vec<String>,
}

/// Pestaña de consulta y la conexión a la que pertenece.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    pub title: String,
    pub sql: String,
    /// Sin conexión si no está ligada a ninguna.
    pub connection: Option<Target>,
}

/// Ficha de un objeto que estaba abierta.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub schema: String,
    pub name: String,
    pub kind: String,
    pub oid: u32,
    /// (código, código del servidor) si tenía cambios sin compilar.
    pub code: Option<(String, String)>,
    pub connection: Target,
}

/// Lo que identifica a una conexión fuera de esta base de datos local.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub ssh_host: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
}

impl Target {
    fn of(p: &Profile) -> Self {
        let ssh_host = if p.ssh_enabled { p.ssh_host.clone() } else { String::new() };
        Self { ssh_host, host: p.host.clone(), port: p.port, database: p.database.clone(), user: p.user.clone() }
    }

    /// La conexión registrada a ese servidor y base; si hay varias, la del
    /// mismo usuario.
    fn find<'a>(&self, saved: &'a [Profile]) -> Option<&'a Profile> {
        let same = |p: &&Profile| {
            p.database == self.database
                && p.port == self.port
                && p.host.eq_ignore_ascii_case(&self.host)
                && Self::of(p).ssh_host.eq_ignore_ascii_case(&self.ssh_host)
        };
        saved.iter().filter(same).find(|p| p.user == self.user).or_else(|| saved.iter().find(same))
    }
}

/// Qué partes de un archivo se quieren importar.
#[derive(Clone, Copy)]
pub struct Parts {
    pub connections: bool,
    pub templates: bool,
    pub favorites: bool,
    pub settings: bool,
    pub queries: bool,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub added: Vec<i64>,
    pub existing: usize,
    pub templates: usize,
    pub favorites: usize,
    /// (título, SQL, conexión) de las pestañas que hay que abrir.
    pub queries: Vec<(String, String, Option<i64>)>,
    /// Fichas que hay que abrir, como se guardan entre ejecuciones.
    pub windows: Vec<Value>,
}

fn window(v: &Value, connection: Target) -> Option<Window> {
    Some(Window {
        schema: v["schema"].as_str()?.into(),
        name: v["name"].as_str()?.into(),
        kind: v["kind"].as_str()?.into(),
        oid: u32::try_from(v["oid"].as_u64()?).ok()?,
        code: v["code"][0].as_str().zip(v["code"][1].as_str()).map(|(a, b)| (a.into(), b.into())),
        connection,
    })
}

fn target(c: &Value) -> Option<Target> {
    let text = |name: &str| c[name].as_str().unwrap_or_default().to_string();
    c.is_object().then(|| Target {
        ssh_host: text("ssh_host"),
        host: text("host"),
        port: c["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(5432),
        database: text("database"),
        user: text("user"),
    })
}

fn target_json(c: &Target) -> Value {
    json!({"ssh_host": c.ssh_host, "host": c.host, "port": c.port, "database": c.database, "user": c.user})
}

/// Lo que identifica a una conexión para no repetirla dentro de un archivo.
fn key(p: &Profile) -> (super::store::ServerKey, String, String) {
    (p.server_key(), p.database.clone(), p.user.clone())
}

impl Config {
    /// Toda la configuración guardada.
    pub fn current(store: &Store) -> Result<Self> {
        let templates = store.setting("templates")?.and_then(|t| Templates::from_json(&t)).unwrap_or_default();
        let favorites = store.setting("favorites")?.map(|t| favorites::from_json(&t)).unwrap_or_default();
        let mut settings = BTreeMap::new();
        for name in SETTINGS {
            if let Some(value) = store.setting(name)? {
                settings.insert(name.to_string(), value);
            }
        }
        let connections = store.profiles()?;
        let queries = store
            .tabs()?
            .into_iter()
            .filter(|t| !t.sql.trim().is_empty())
            .map(|t| Query {
                connection: connections.iter().find(|p| Some(p.id) == t.conn).map(Target::of),
                title: t.title,
                sql: t.sql,
            })
            .collect();
        let saved = store.setting("object_windows")?.unwrap_or_default();
        let windows = serde_json::from_str::<Vec<Value>>(&saved)
            .unwrap_or_default()
            .iter()
            .filter_map(|v| {
                let id = v["conn"].as_i64()?;
                window(v, Target::of(connections.iter().find(|p| p.id == id)?))
            })
            .collect();
        Ok(Self { connections, templates: Some(templates), favorites, queries, windows, settings, notes: Vec::new() })
    }

    pub fn to_json(&self) -> Result<String> {
        let connections: Vec<Value> = self
            .connections
            .iter()
            .map(|p| {
                json!({
                    "name": p.name, "host": p.host, "port": p.port, "database": p.database, "user": p.user,
                    "ssl_mode": p.ssl_mode, "autoconnect": p.autoconnect, "show_system": p.show_system,
                    "host_alias": p.host_alias, "ssh_enabled": p.ssh_enabled, "ssh_host": p.ssh_host,
                    "ssh_port": p.ssh_port, "ssh_user": p.ssh_user, "ssh_key": p.ssh_key,
                    "ssh_accept_new": p.ssh_accept_new, "ssh_use_key": p.ssh_use_key,
                    "row_limit": p.row_limit, "load_limit": p.load_limit, "manual_commit": p.manual_commit,
                    "http_tunnel": p.http_tunnel,
                })
            })
            .collect();
        let templates = self.templates.as_ref().map(|t| serde_json::from_str::<Value>(&t.to_json())).transpose()?;
        let favorites: Value = serde_json::from_str(&favorites::to_json(&self.favorites))?;
        let queries: Vec<Value> = self
            .queries
            .iter()
            .map(|q| {
                let connection = q.connection.as_ref().map(target_json);
                json!({"title": q.title, "sql": super::sql::redact(&q.sql), "connection": connection})
            })
            .collect();
        let windows: Vec<Value> = self
            .windows
            .iter()
            .map(|w| {
                json!({
                    "schema": w.schema, "name": w.name, "kind": w.kind, "oid": w.oid, "code": w.code,
                    "connection": target_json(&w.connection),
                })
            })
            .collect();
        let file = json!({
            "format": FORMAT, "version": 1, "connections": connections,
            "templates": templates, "favorites": favorites, "queries": queries, "windows": windows, "settings": self.settings,
        });
        Ok(serde_json::to_string_pretty(&file)?)
    }

    fn from_json(text: &str) -> Result<Self> {
        let v: Value = serde_json::from_str(text).context(tr("El archivo no es una configuración válida"))?;
        if v["format"] != FORMAT {
            bail!(tr("El archivo no es una configuración de SQLManager"));
        }
        if v["version"].as_u64() != Some(1) {
            bail!(tr("El archivo es de una versión más nueva de SQLManager"));
        }
        let mut connections = Vec::new();
        for (i, c) in v["connections"].as_array().into_iter().flatten().enumerate() {
            let d = Profile::default();
            let text = |name: &str, or: &str| c[name].as_str().unwrap_or(or).to_string();
            let flag = |name: &str, or: bool| c[name].as_bool().unwrap_or(or);
            let number = |name: &str, or: u64| c[name].as_u64().unwrap_or(or);
            let port = |name: &str, or: u16| u16::try_from(number(name, or.into())).unwrap_or(or);
            let (host, database) = (text("host", ""), text("database", ""));
            if host.is_empty() || database.is_empty() {
                bail!("{}", fill(tr("La conexión {} no indica servidor y base"), &[&(i + 1)]));
            }
            connections.push(Profile {
                id: 0,
                name: text("name", &fill(tr("{} en {}"), &[&database, &host])),
                port: port("port", d.port),
                user: text("user", &d.user),
                ssl_mode: text("ssl_mode", &d.ssl_mode),
                autoconnect: flag("autoconnect", d.autoconnect),
                show_system: flag("show_system", d.show_system),
                host_alias: text("host_alias", ""),
                ssh_enabled: flag("ssh_enabled", false),
                ssh_host: text("ssh_host", ""),
                ssh_port: port("ssh_port", d.ssh_port),
                ssh_user: text("ssh_user", ""),
                ssh_key: text("ssh_key", ""),
                ssh_accept_new: flag("ssh_accept_new", false),
                ssh_use_key: flag("ssh_use_key", false),
                row_limit: number("row_limit", d.row_limit.into()) as u32,
                load_limit: number("load_limit", d.load_limit.into()) as u32,
                manual_commit: flag("manual_commit", false),
                http_tunnel: flag("http_tunnel", false),
                host,
                database,
            });
        }
        let templates = match &v["templates"] {
            Value::Null => None,
            t => Some(Templates::from_json(&t.to_string()).context(tr("Las plantillas del archivo no son válidas"))?),
        };
        let favorites = favorites::from_json(&v["favorites"].to_string());
        let settings = SETTINGS
            .iter()
            .filter_map(|&name| Some((name.to_string(), v["settings"][name].as_str()?.to_string())))
            .collect();
        let queries = v["queries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|q| {
                let connection = target(&q["connection"]);
                Some(Query { title: q["title"].as_str()?.into(), sql: q["sql"].as_str()?.into(), connection })
            })
            .collect();
        let windows = v["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| window(w, target(&w["connection"])?))
            .collect();
        Ok(Self { connections, templates, favorites, queries, windows, settings, notes: Vec::new() })
    }

    /// Acepta el archivo propio o el `.reg` de la aplicación anterior.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let text = decode(bytes)?;
        let start = text.trim_start();
        if start.starts_with("Windows Registry Editor") || start.starts_with("REGEDIT4") {
            from_reg(start)
        } else {
            Self::from_json(start)
        }
    }

    /// Cuántas de sus conexiones ya están guardadas.
    pub fn already_saved(&self, saved: &[Profile]) -> usize {
        self.connections.iter().filter(|p| Target::of(p).find(saved).is_some()).count()
    }

    /// Añade sin reemplazar. Si ya hay una conexión al mismo servidor y base,
    /// no se toca y recibe las consultas y fichas del archivo.
    pub fn apply(&self, store: &Store, parts: Parts) -> Result<Summary> {
        let mut summary = Summary::default();
        if parts.connections {
            let saved = store.profiles()?;
            let mut added = HashSet::new();
            for p in &self.connections {
                if Target::of(p).find(&saved).is_none() && added.insert(key(p)) {
                    summary.added.push(store.save_profile(&Profile { id: 0, ..p.clone() })?);
                } else {
                    summary.existing += 1;
                }
            }
        }
        if let (true, Some(new)) = (parts.templates, &self.templates) {
            let mut all = store.setting("templates")?.and_then(|t| Templates::from_json(&t)).unwrap_or_default();
            // La misma abreviatura se sustituye por la importada.
            for t in &new.list {
                let same = |x: &templates::Template| x.abbreviation.eq_ignore_ascii_case(&t.abbreviation);
                match all.list.iter_mut().find(|x| same(x)) {
                    Some(old) => *old = t.clone(),
                    None => all.list.push(t.clone()),
                }
            }
            all.case = new.case;
            store.set_setting("templates", &all.to_json())?;
            summary.templates = new.list.len();
        }
        if parts.favorites && !self.favorites.is_empty() {
            let mut all = store.setting("favorites")?.map(|t| favorites::from_json(&t)).unwrap_or_default();
            for f in &self.favorites {
                // Otra distinta con el mismo nombre se conserva junto a ella.
                if !all.iter().any(|x| x.sql == f.sql && x.name.starts_with(&f.name)) {
                    let name = free_name(&f.name, |n| all.iter().any(|x| x.name == n));
                    favorites::put(&mut all, Favorite { name, sql: f.sql.clone() });
                }
            }
            store.set_setting("favorites", &favorites::to_json(&all))?;
            summary.favorites = self.favorites.len();
        }
        if parts.queries {
            let saved = store.profiles()?;
            for q in &self.queries {
                let conn = q.connection.as_ref().and_then(|t| t.find(&saved)).map(|p| p.id);
                // Sin su conexión la consulta no sabría dónde ejecutarse.
                if q.connection.is_none() || conn.is_some() {
                    summary.queries.push((q.title.clone(), q.sql.clone(), conn));
                }
            }
            for w in &self.windows {
                if let Some(p) = w.connection.find(&saved) {
                    summary.windows.push(json!({
                        "conn": p.id, "schema": w.schema, "name": w.name, "kind": w.kind, "oid": w.oid, "code": w.code,
                    }));
                }
            }
        }
        if parts.settings {
            for (name, value) in &self.settings {
                store.set_setting(name, value)?;
            }
        }
        Ok(summary)
    }
}

/// `name`, o `name (2)`, `(3)`… si ya está en uso.
pub fn free_name(name: &str, used: impl Fn(&str) -> bool) -> String {
    let mut candidate = name.to_string();
    let mut n = 1;
    while used(&candidate) {
        n += 1;
        candidate = format!("{name} ({n})");
    }
    candidate
}

/// UTF-16 (como exporta el Registro de Windows) o UTF-8.
fn decode(bytes: &[u8]) -> Result<String> {
    let wide = |le: bool| {
        let units = bytes[2..].chunks_exact(2).map(|c| {
            let pair = [c[0], c[1]];
            if le { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) }
        });
        char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect()
    };
    Ok(match bytes {
        [0xff, 0xfe, ..] => wide(true),
        [0xfe, 0xff, ..] => wide(false),
        _ => {
            let text = std::str::from_utf8(bytes).context(tr("No se reconoce la codificación del archivo"))?;
            text.trim_start_matches('\u{feff}').to_string()
        }
    })
}

/// Lee `"texto"` con sus escapes; devuelve el contenido y lo que sigue.
fn quoted(s: &str) -> Option<(String, &str)> {
    let mut chars = s.strip_prefix('"')?.char_indices();
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 2..])),
            '\\' => out.push(chars.next()?.1),
            c => out.push(c),
        }
    }
    None
}

type Values = BTreeMap<String, String>;

/// `hex(7):` es un texto de varias líneas en UTF-16; devuelve lo que sigue.
fn lines(value: &str) -> Option<(String, &str)> {
    let mut rest = value.strip_prefix("hex(7):")?;
    let mut bytes = Vec::new();
    loop {
        let end = rest.find('\n').unwrap_or(rest.len());
        let line = rest[..end].trim();
        let more = line.ends_with('\\');
        for byte in line.trim_end_matches('\\').split(',').filter(|b| !b.is_empty()) {
            bytes.push(u8::from_str_radix(byte.trim(), 16).ok()?);
        }
        if !more || end == rest.len() {
            rest = &rest[end..];
            break;
        }
        rest = &rest[end + 1..];
    }
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let text = String::from_utf16_lossy(&units);
    Some((text.trim_end_matches('\0').replace('\0', "\n"), rest))
}

/// `…\DBForms\<base>\SQLEditor\Queries3` y su subclave `Names`.
fn editor_key(path: &str) -> Option<(&str, &str, bool)> {
    let mut parts = path.strip_prefix("Forms\\DBForms\\")?.split('\\');
    let (alias, editor, group) = (parts.next()?, parts.next()?, parts.next()?);
    let names = match parts.next() {
        None => false,
        Some("Names") => true,
        Some(_) => return None,
    };
    (editor == "SQLEditor" && group.starts_with("Queries") && parts.next().is_none()).then_some((alias, group, names))
}

/// Claves del archivo (la ruta tras `\PostgreSQL Manager\`) con sus valores de
/// texto y numéricos.
fn registry(text: &str) -> Vec<(String, Values)> {
    let mut out: Vec<(String, Values)> = Vec::new();
    let mut wanted = false;
    let mut rest = text;
    while !rest.is_empty() {
        let line_end = rest.find('\n').map_or(rest.len(), |i| i + 1);
        let line = rest[..line_end].trim_end();
        if let Some(path) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let path = path.split_once("\\PostgreSQL Manager\\").map_or("", |p| p.1);
            wanted = path.starts_with("Repository\\Databases\\")
                || path.starts_with("KeyTemplates\\")
                || editor_key(path).is_some();
            if wanted {
                out.push((path.to_string(), Values::new()));
            }
        } else if let Some((name, after)) = quoted(rest) {
            // Un texto puede ocupar varias líneas.
            if let Some(value) = after.strip_prefix('=') {
                let parsed = match quoted(value) {
                    Some((text, tail)) => Some((text, tail)),
                    None if value.starts_with("hex(7):") => lines(value),
                    None => value.strip_prefix("dword:").and_then(|v| {
                        let end = v.find(['\r', '\n']).unwrap_or(v.len());
                        Some((u32::from_str_radix(&v[..end], 16).ok()?.to_string(), &v[end..]))
                    }),
                };
                if let Some((value, tail)) = parsed {
                    if let (true, Some(last)) = (wanted, out.last_mut()) {
                        last.1.insert(name, value);
                    }
                    rest = &tail[tail.find('\n').map_or(tail.len(), |i| i + 1)..];
                    continue;
                }
            }
        }
        rest = &rest[line_end..];
    }
    out
}

/// `<caret>` marca el cursor y `<~0D~>` es un carácter por su código.
fn template_text(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("<caret>") {
            out += templates::CURSOR;
            rest = after;
            continue;
        }
        let code = rest.strip_prefix("<~").and_then(|r| {
            let (hex, after) = r.split_once("~>")?;
            Some((char::from_u32(u32::from_str_radix(hex, 16).ok()?)?, after))
        });
        match code {
            Some((decoded, after)) => {
                out.push(decoded);
                rest = after;
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out.replace('\r', "").trim_end_matches('\n').to_string()
}

fn from_reg(text: &str) -> Result<Config> {
    let mut config = Config::default();
    let mut templates = Vec::new();
    let (mut passwords, mut skipped, mut tunnels) = (0, 0, 0);
    // Por el alias de la base: su conexión, y los textos y nombres de sus pestañas.
    let mut targets = BTreeMap::new();
    let mut texts = BTreeMap::<(String, String, u32), String>::new();
    let mut titles = BTreeMap::<(String, String, u32), String>::new();
    for (path, values) in registry(text) {
        if let Some((alias, group, names)) = editor_key(&path) {
            let map = if names { &mut titles } else { &mut texts };
            for (number, value) in values {
                if let Ok(number) = number.parse() {
                    map.insert((alias.to_string(), group.to_string(), number), value);
                }
            }
            continue;
        }
        let get = |name: &str| values.get(name).map(String::as_str).unwrap_or_default();
        let parts: Vec<&str> = path.split('\\').collect();
        if parts[0] == "KeyTemplates" {
            if parts.len() == 2 && !get("Name").is_empty() {
                templates.push(templates::Template {
                    abbreviation: get("Name").to_string(),
                    expansion: template_text(get("Value")),
                    active: !get("Active").eq_ignore_ascii_case("false"),
                });
            }
            continue;
        }
        // Las subclaves de cada base guardan datos de sus ventanas.
        if parts.len() != 3 {
            continue;
        }
        let (database, host) = (get("Name"), get("Host"));
        let kind = get("DBConnectionType").to_ascii_lowercase();
        if database.is_empty() || host.is_empty() || kind.contains("http") {
            skipped += 1;
            continue;
        }
        let d = Profile::default();
        let port = get("Port").parse().unwrap_or(d.port);
        let mut p = Profile {
            name: get("Alias").to_string(),
            host: host.to_string(),
            port,
            database: database.to_string(),
            user: get("Login").to_string(),
            ssl_mode: match get("SSLMode").to_ascii_lowercase().as_str() {
                m if m.ends_with("disable") => "disable",
                m if m.ends_with("require") => "require",
                m if m.contains("verify") => "verify-full",
                _ => "prefer",
            }
            .into(),
            autoconnect: get("AutoConnect").eq_ignore_ascii_case("true"),
            show_system: get("ShowSysObjects").eq_ignore_ascii_case("true"),
            host_alias: get("HostAlias").to_string(),
            row_limit: get("LimitRecords").parse().unwrap_or(d.row_limit),
            ..d
        };
        // El nombre automático «base on servidor» se pasa al de esta aplicación.
        let automatic = [format!("{database} on {host}"), format!("{database} on {host}:{port}")];
        if p.name.is_empty() || automatic.iter().any(|a| a.eq_ignore_ascii_case(&p.name)) {
            p.name = fill(tr("{} en {}"), &[&database, &super::store::address(host, port)]);
        }
        if kind.contains("ssh") {
            // Allí «Host» era el equipo SSH y la base se veía desde él.
            tunnels += 1;
            p.ssh_enabled = true;
            p.ssh_host = p.host;
            p.host = match get("SSHRemoteHost") {
                "" => "localhost".into(),
                remote => remote.into(),
            };
            p.ssh_port = get("SSHPort").parse().unwrap_or(22);
            p.ssh_user = get("SSHLogin").to_string();
            p.ssh_key = get("SSHKeyFile").to_string();
            p.ssh_use_key = get("SSHUseKeyFile").eq_ignore_ascii_case("true");
        }
        targets.insert(get("Alias").to_string(), Target::of(&p));
        passwords += usize::from(!get("EncryptedPassword").is_empty() || !get("EncryptedSSHPassword").is_empty());
        config.connections.push(p);
    }
    let mut orphans = 0;
    for (key, sql) in texts {
        if sql.trim().is_empty() {
            continue;
        }
        let Some(target) = targets.get(&key.0) else {
            orphans += 1;
            continue;
        };
        let title = titles.get(&key).cloned().unwrap_or_else(|| fill(tr("Consulta {}"), &[&(key.2 + 1)]));
        let query = Query { title, sql: sql.replace('\r', ""), connection: Some(target.clone()) };
        if !config.queries.contains(&query) {
            config.queries.push(query);
        }
    }
    if orphans > 0 {
        config.notes.push(fill(tr("Se omitieron {} consultas de bases que ya no están registradas."), &[&orphans]));
    }
    if config.connections.is_empty() && templates.is_empty() {
        bail!(tr("El archivo no contiene conexiones ni plantillas de la aplicación anterior"));
    }
    if passwords > 0 {
        config.notes.push(fill(tr("Las contraseñas de {} conexiones están cifradas y no se trasladan: hay que escribirlas."), &[&passwords]));
    }
    if tunnels > 0 {
        config.notes.push(fill(tr("Revise los datos del túnel SSH de {} conexiones."), &[&tunnels]));
    }
    if skipped > 0 {
        config.notes.push(fill(tr("Se omitieron {} registros incompletos o con túnel HTTP."), &[&skipped]));
    }
    if !templates.is_empty() {
        config.templates = Some(Templates { list: templates, case: templates::Case::AsIs });
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REG: &str = r#"Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\Software\EMS\PostgreSQL Manager\Repository\Databases\Item0]
"Alias"="ventas on srv"
"Name"="ventas"
"Host"="srv"
"Port"="5432"
"Login"="ana"
"SSLMode"="pgsslPrefer"
"EncryptedPassword"="XYZ"
"CollectScript"="linea 1
linea \"2\""
"LimitRecords"=dword:000001f4

[HKEY_CURRENT_USER\Software\EMS\PostgreSQL Manager\Repository\Databases\Item0\ConnParams]
"Name"="otra"

[HKEY_CURRENT_USER\Software\EMS\PostgreSQL Manager\Forms\DBForms\ventas on srv\SQLEditor\Queries3]
"0"=hex(7):53,00,45,00,4c,00,45,00,43,00,54,00,00,00,31,\
  00,3b,00,00,00,00,00
"1"=hex(7):00,00

[HKEY_CURRENT_USER\Software\EMS\PostgreSQL Manager\Forms\DBForms\ventas on srv\SQLEditor\Queries3\Names]
"0"="Stock"

[HKEY_CURRENT_USER\Software\EMS\PostgreSQL Manager\KeyTemplates\Item0]
"Active"="True"
"Name"="S*"
"Value"="SELECT * FROM <caret><~0D~><~0A~>"
"#;

    #[test]
    fn migrates_the_old_file_and_round_trips() {
        let utf16: Vec<u8> =
            [0xff, 0xfe].into_iter().chain(REG.replace('\n', "\r\n").encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let old = Config::read(&utf16).unwrap();
        let p = &old.connections[0];
        assert_eq!(old.connections.len(), 1);
        assert_eq!((p.name.as_str(), p.user.as_str(), p.row_limit, p.ssl_mode.as_str()), ("ventas en srv", "ana", 500, "prefer"));
        assert_eq!(old.templates.as_ref().unwrap().list[0].expansion, "SELECT * FROM {cursor}");
        assert!(old.notes[0].contains('1'));
        assert_eq!(old.queries.len(), 1);
        assert_eq!((old.queries[0].title.as_str(), old.queries[0].sql.as_str()), ("Stock", "SELECT\n1;"));

        let json = old.to_json().unwrap();
        assert!(!json.contains("XYZ"));
        let again = Config::read(json.as_bytes()).unwrap();
        assert_eq!((&again.connections, &again.templates), (&old.connections, &old.templates));
        assert_eq!(again.queries, old.queries);

        let dir = std::env::temp_dir().join(format!("pgmrt-config-{}", std::process::id()));
        let store = Store::open(&dir.join("c.db")).unwrap();
        let all = Parts { connections: true, templates: true, favorites: true, settings: true, queries: true };
        let first = again.apply(&store, all).unwrap();
        assert_eq!((first.added.len(), first.queries[0].2), (1, Some(first.added[0])));
        let second = again.apply(&store, all).unwrap();
        assert_eq!((second.added.len(), second.existing), (0, 1));
        assert_eq!(again.already_saved(&store.profiles().unwrap()), 1);
        // La abreviatura repetida no se duplica.
        let list = Config::current(&store).unwrap().templates.unwrap().list;
        assert_eq!(list.iter().filter(|t| t.abbreviation.eq_ignore_ascii_case("s*")).count(), 1);
        // Con otro usuario sigue siendo la misma base: no se añade otra
        // conexión y recibe las consultas y fichas.
        let mut other = Config::read(json.as_bytes()).unwrap();
        other.connections[0].user = "otro".into();
        let target = Target { user: "otro".into(), ..other.queries[0].connection.clone().unwrap() };
        other.queries[0].connection = Some(target.clone());
        other.windows.push(Window {
            schema: "public".into(),
            name: "stock".into(),
            kind: "r".into(),
            oid: 5,
            code: None,
            connection: target,
        });
        let third = Config::read(other.to_json().unwrap().as_bytes()).unwrap().apply(&store, all).unwrap();
        let id = store.profiles().unwrap()[0].id;
        assert_eq!((third.added.len(), third.existing, store.profiles().unwrap().len()), (0, 1, 1));
        assert_eq!((third.queries[0].2, third.windows[0]["conn"].as_i64()), (Some(id), Some(id)));
        assert_eq!(free_name("a", |n| n == "a" || n == "a (2)"), "a (3)");
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(Config::read(b"{}").is_err());
    }
}
