//! Conexiones guardadas e historial de consultas (SQLite local).
use crate::i18n::{fill, tr};
use super::secrets;
use super::sql;
use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Profile {
    /// 0 mientras no se haya guardado.
    pub id: i64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// disable | prefer | require | verify-full
    pub ssl_mode: String,
    pub autoconnect: bool,
    /// Muestra `pg_catalog` e `information_schema` en el árbol.
    pub show_system: bool,
    /// Nombre opcional del servidor en el árbol.
    pub host_alias: String,
    pub ssh_enabled: bool,
    pub ssh_host: String,
    pub ssh_port: u16,
    pub ssh_user: String,
    /// Ruta de la clave privada; vacía usa las de ssh.
    pub ssh_key: String,
    pub ssh_accept_new: bool,
    pub ssh_use_key: bool,
    /// El túnel es un proxy HTTP (`CONNECT`) en vez de SSH; usa los campos
    /// `ssh_host`, `ssh_port` y `ssh_user` para el proxy.
    pub http_tunnel: bool,
    /// LIMIT de las consultas generadas para tablas y vistas; 0 = todas.
    pub row_limit: u32,
    /// Filas que se cargan en la rejilla; 0 = todas.
    pub load_limit: u32,
    /// Cada ejecución abre una transacción que hay que confirmar.
    pub manual_commit: bool,
}

/// Cuántas conexiones recientes se recuerdan.
const RECENT: usize = 10;

/// `servidor:puerto`; el puerto habitual de PostgreSQL no se muestra.
pub fn address(host: &str, port: u16) -> String {
    match port {
        5432 => host.to_string(),
        _ => format!("{host}:{port}"),
    }
}

/// Como se nombra al servidor de `p`: su alias o, si no tiene, su dirección.
pub fn server_label(p: &Profile) -> String {
    match p.host_alias.trim() {
        "" => address(&p.host, p.port),
        alias => alias.to_string(),
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: 0,
            name: tr("Nueva conexión").into(),
            host: "localhost".into(),
            port: 5432,
            database: "postgres".into(),
            user: "postgres".into(),
            ssl_mode: "prefer".into(),
            autoconnect: false,
            show_system: false,
            host_alias: String::new(),
            ssh_enabled: false,
            ssh_host: String::new(),
            ssh_port: 22,
            ssh_user: String::new(),
            ssh_key: String::new(),
            ssh_accept_new: false,
            ssh_use_key: false,
            http_tunnel: false,
            row_limit: 1000,
            load_limit: 3000,
            manual_commit: false,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HistoryEntry {
    pub at: String,
    pub connection: String,
    pub database: String,
    pub sql: String,
    pub millis: i64,
    pub rows: i64,
    pub error: Option<String>,
}

/// (servidor SSH, servidor, puerto): la misma dirección detrás de dos
/// túneles distintos son dos servidores.
pub type ServerKey = (String, String, u16);

impl Profile {
    pub fn server_key(&self) -> ServerKey {
        let via = if self.ssh_enabled { self.ssh_host.to_lowercase() } else { String::new() };
        (via, self.host.to_lowercase(), self.port)
    }
}

/// Copia a `target` los datos de servidor que cambiaron entre `before` y `after`.
/// Lo que no se tocó se respeta (p. ej. usuarios distintos por base).
pub fn apply_server_changes(target: &mut Profile, before: &Profile, after: &Profile) {
    macro_rules! copy {
        ($($field:ident),*) => {$(
            if before.$field != after.$field {
                target.$field = after.$field.clone();
            }
        )*};
    }
    copy!(host, port, user, ssl_mode, host_alias, ssh_enabled, ssh_host, ssh_port, ssh_user, ssh_key);
    copy!(ssh_accept_new, ssh_use_key, http_tunnel);
}

/// Agrupa por servidor conservando el orden alfabético interno.
pub fn by_server(profiles: &[Profile]) -> Vec<(ServerKey, Vec<Profile>)> {
    let mut groups = std::collections::BTreeMap::<ServerKey, Vec<Profile>>::new();
    for p in profiles {
        groups.entry(p.server_key()).or_default().push(p.clone());
    }
    groups.into_iter().collect()
}

/// Pestaña del editor tal como se guarda entre ejecuciones.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SavedTab {
    pub title: String,
    pub sql: String,
    pub conn: Option<i64>,
    pub active: bool,
}

pub struct Store(Connection);

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let db = Connection::open(path)?;
        // El historial puede contener datos sensibles: solo lo lee su dueño.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS connections(
               id INTEGER PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL,
               port INTEGER NOT NULL, database TEXT NOT NULL, user TEXT NOT NULL,
               ssl_mode TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS tabs(
               position INTEGER PRIMARY KEY, title TEXT NOT NULL, sql TEXT NOT NULL,
               conn INTEGER, active INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS history(
               id INTEGER PRIMARY KEY, at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
               connection TEXT NOT NULL, database TEXT NOT NULL, sql TEXT NOT NULL,
               millis INTEGER NOT NULL, rows INTEGER NOT NULL, error TEXT);",
        )?;
        // Columnas añadidas después de la primera versión.
        for (column, definition) in [
            ("autoconnect", "INTEGER NOT NULL DEFAULT 0"),
            ("show_system", "INTEGER NOT NULL DEFAULT 0"),
            ("host_alias", "TEXT NOT NULL DEFAULT ''"),
            ("ssh_enabled", "INTEGER NOT NULL DEFAULT 0"),
            ("ssh_host", "TEXT NOT NULL DEFAULT ''"),
            ("ssh_port", "INTEGER NOT NULL DEFAULT 22"),
            ("ssh_user", "TEXT NOT NULL DEFAULT ''"),
            ("ssh_key", "TEXT NOT NULL DEFAULT ''"),
            ("ssh_accept_new", "INTEGER NOT NULL DEFAULT 0"),
            ("ssh_use_key", "INTEGER NOT NULL DEFAULT 0"),
            ("row_limit", "INTEGER NOT NULL DEFAULT 1000"),
            ("load_limit", "INTEGER NOT NULL DEFAULT 3000"),
            ("manual_commit", "INTEGER NOT NULL DEFAULT 0"),
            ("http_tunnel", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let exists: bool = db.query_row(
                "SELECT count(*) > 0 FROM pragma_table_info('connections') WHERE name = ?1",
                [column],
                |r| r.get(0),
            )?;
            if !exists {
                db.execute_batch(&format!("ALTER TABLE connections ADD COLUMN {column} {definition}"))?;
                // Quien ya tenía una clave indicada la sigue usando.
                if column == "ssh_use_key" {
                    db.execute_batch("UPDATE connections SET ssh_use_key = 1 WHERE ssh_key <> ''")?;
                }
            }
        }
        Ok(Self(db))
    }

    /// Fecha y hora locales.
    pub fn now(&self) -> (String, String) {
        self.0
            .query_row("SELECT date('now','localtime'), time('now','localtime')", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap_or_default()
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let mut q = self.0.prepare("SELECT value FROM settings WHERE key = ?1")?;
        let mut rows = q.query_map([key], |r| r.get(0))?;
        Ok(rows.next().transpose()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.0.execute("INSERT OR REPLACE INTO settings VALUES(?1, ?2)", [key, value])?;
        Ok(())
    }

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let mut q = self.0.prepare(
            "SELECT id,name,host,port,database,user,ssl_mode,autoconnect,show_system,
                    host_alias,ssh_enabled,ssh_host,ssh_port,ssh_user,ssh_key,ssh_accept_new,
                    ssh_use_key,row_limit,load_limit,manual_commit,http_tunnel
             FROM connections ORDER BY name COLLATE NOCASE",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Profile {
                id: r.get(0)?,
                name: r.get(1)?,
                host: r.get(2)?,
                port: r.get(3)?,
                database: r.get(4)?,
                user: r.get(5)?,
                ssl_mode: r.get(6)?,
                autoconnect: r.get(7)?,
                show_system: r.get(8)?,
                host_alias: r.get(9)?,
                ssh_enabled: r.get(10)?,
                ssh_host: r.get(11)?,
                ssh_port: r.get(12)?,
                ssh_user: r.get(13)?,
                ssh_key: r.get(14)?,
                ssh_accept_new: r.get(15)?,
                ssh_use_key: r.get(16)?,
                row_limit: r.get(17)?,
                load_limit: r.get(18)?,
                manual_commit: r.get(19)?,
                http_tunnel: r.get(20)?,
            })
        })?;
        let mut list = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for p in &mut list {
            // Sin alias propios: el nombre siempre sale de la base y el servidor.
            p.name = fill(tr("{} en {}"), &[&p.database, &server_label(p)]);
        }
        Ok(list)
    }

    /// Inserta o actualiza y devuelve el id.
    pub fn save_profile(&self, p: &Profile) -> Result<i64> {
        let id = (p.id != 0).then_some(p.id);
        // Al cambiar de tipo de túnel se olvida la contraseña guardada: era
        // para otro servidor, y al proxy viajaría sin cifrar.
        let kind: Option<bool> = self
            .0
            .query_row("SELECT http_tunnel FROM connections WHERE id = ?1", [p.id], |r| r.get(0))
            .ok();
        if kind.is_some_and(|k| k != p.http_tunnel) {
            save_ssh_secret(p.id, "")?;
        }
        self.0.execute(
            "INSERT OR REPLACE INTO connections
               (id,name,host,port,database,user,ssl_mode,autoconnect,show_system,
                host_alias,ssh_enabled,ssh_host,ssh_port,ssh_user,ssh_key,ssh_accept_new,
                ssh_use_key,row_limit,load_limit,manual_commit,http_tunnel)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
            params![
                id, p.name, p.host, p.port, p.database, p.user, p.ssl_mode, p.autoconnect, p.show_system,
                p.host_alias, p.ssh_enabled, p.ssh_host, p.ssh_port, p.ssh_user, p.ssh_key, p.ssh_accept_new,
                p.ssh_use_key, p.row_limit, p.load_limit, p.manual_commit, p.http_tunnel
            ],
        )?;
        Ok(id.unwrap_or_else(|| self.0.last_insert_rowid()))
    }

    /// Copia el alias del servidor de `p` a las demás bases del mismo servidor.
    pub fn set_host_alias(&self, p: &Profile) -> Result<()> {
        for other in self.profiles()? {
            if other.server_key() == p.server_key() && other.host_alias != p.host_alias {
                self.0.execute("UPDATE connections SET host_alias=?1 WHERE id=?2", params![p.host_alias, other.id])?;
            }
        }
        Ok(())
    }

    pub fn delete_profile(&self, id: i64) -> Result<()> {
        self.0.execute("DELETE FROM connections WHERE id=?1", [id])?;
        // Sus ids pueden reutilizarse: no debe quedar entre las recientes.
        self.save_recent(self.recent()?.into_iter().filter(|&i| i != id))
    }

    /// Ids de las últimas conexiones abiertas, la más reciente primero.
    pub fn recent(&self) -> Result<Vec<i64>> {
        let saved = self.setting("recent_connections")?.unwrap_or_default();
        Ok(saved.split(',').filter_map(|i| i.parse().ok()).collect())
    }

    pub fn add_recent(&self, id: i64) -> Result<()> {
        let others = self.recent()?.into_iter().filter(|&i| i != id);
        self.save_recent(std::iter::once(id).chain(others))
    }

    fn save_recent(&self, ids: impl Iterator<Item = i64>) -> Result<()> {
        let list: Vec<String> = ids.take(RECENT).map(|i| i.to_string()).collect();
        self.set_setting("recent_connections", &list.join(","))
    }

    /// Sustituye las pestañas guardadas. Las contraseñas se enmascaran.
    pub fn save_tabs(&self, tabs: &[SavedTab]) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        tx.execute("DELETE FROM tabs", [])?;
        for (i, t) in tabs.iter().enumerate() {
            tx.execute(
                "INSERT INTO tabs(position,title,sql,conn,active) VALUES(?1,?2,?3,?4,?5)",
                params![i as i64, t.title, sql::redact(&t.sql), t.conn, t.active],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub fn tabs(&self) -> Result<Vec<SavedTab>> {
        let mut q = self.0.prepare("SELECT title,sql,conn,active FROM tabs ORDER BY position")?;
        let rows =
            q.query_map([], |r| Ok(SavedTab { title: r.get(0)?, sql: r.get(1)?, conn: r.get(2)?, active: r.get(3)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_history(&self, e: &HistoryEntry) -> Result<()> {
        // El mensaje de error puede repetir parte del SQL.
        let text = sql::redact(&e.sql);
        let error = e.error.as_ref().map(|m| {
            if text == e.sql { m.clone() } else { tr("error (detalle omitido: la consulta incluye una contraseña)").into() }
        });
        self.0.execute(
            "INSERT INTO history(connection,database,sql,millis,rows,error) VALUES(?1,?2,?3,?4,?5,?6)",
            params![e.connection, e.database, text, e.millis, e.rows, error],
        )?;
        Ok(())
    }

    pub fn history(&self, search: &str, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut q = self.0.prepare(
            "SELECT at,connection,database,sql,millis,rows,error FROM history
             WHERE ?1 = '' OR instr(lower(sql), lower(?1)) > 0 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = q.query_map(params![search, limit as i64], |r| {
            Ok(HistoryEntry {
                at: r.get(0)?,
                connection: r.get(1)?,
                database: r.get(2)?,
                sql: r.get(3)?,
                millis: r.get(4)?,
                rows: r.get(5)?,
                error: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn clear_history(&self) -> Result<()> {
        self.0.execute("DELETE FROM history", [])?;
        Ok(())
    }
}

/// Con datos aparte (`PGMRT_DATA_DIR`) se usa otra entrada del llavero: los ids
/// se repiten entre bases y no deben leer ni borrar las contraseñas reales.
fn service() -> String {
    match std::env::var_os("PGMRT_DATA_DIR") {
        Some(dir) => format!("PgManagerRT [{}]", dir.to_string_lossy()),
        None => "PgManagerRT".into(),
    }
}

/// Las contraseñas van al llavero del sistema, nunca a SQLite.
pub fn save_password(id: i64, password: &str) -> Result<()> {
    save_secret(&id.to_string(), password)
}

/// Contraseñas de varias conexiones de una vez.
pub fn save_passwords(list: &[(i64, String)]) -> Result<()> {
    if list.is_empty() {
        return Ok(());
    }
    let list: Vec<(String, String)> = list.iter().map(|(id, p)| (id.to_string(), p.clone())).collect();
    secrets::save_many(service(), &list)
}

fn save_secret(account: &str, password: &str) -> Result<()> {
    secrets::save(service(), account, password)
}

pub fn load_password(id: i64) -> Result<String> {
    load_secret(&id.to_string())
}

pub fn save_ssh_secret(id: i64, secret: &str) -> Result<()> {
    save_secret(&format!("ssh-{id}"), secret)
}

pub fn load_ssh_secret(id: i64) -> Result<String> {
    load_secret(&format!("ssh-{id}"))
}

fn load_secret(account: &str) -> Result<String> {
    secrets::load(service(), account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_survive_and_hide_passwords() {
        let dir = std::env::temp_dir().join(format!("pgmrt-tabs-{}", std::process::id()));
        let store = Store::open(&dir.join("t.db")).unwrap();
        let tab = |sql: &str| SavedTab { title: "Consulta".into(), sql: sql.into(), conn: Some(3), active: true };
        store.save_tabs(&[tab("SELECT 1"), tab("ALTER ROLE a PASSWORD 'secreto'")]).unwrap();
        let saved = store.tabs().unwrap();
        assert_eq!(saved[0], tab("SELECT 1"));
        assert!(!saved[1].sql.contains("secreto"));
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn server_edit_keeps_untouched_fields() {
        let before = Profile::default();
        let after = Profile { host: "nuevo".into(), port: 6000, ..before.clone() };
        let mut target = Profile { user: "otro".into(), database: "ventas".into(), ..before.clone() };
        apply_server_changes(&mut target, &before, &after);
        assert_eq!((target.host.as_str(), target.port), ("nuevo", 6000));
        assert_eq!((target.user.as_str(), target.database.as_str()), ("otro", "ventas"));
    }

    #[test]
    fn upgrades_old_database_keeping_connections() {
        let path = std::env::temp_dir().join(format!("pgmrt-old-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE connections(id INTEGER PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL,
                   port INTEGER NOT NULL, database TEXT NOT NULL, user TEXT NOT NULL, ssl_mode TEXT NOT NULL);
                 INSERT INTO connections VALUES(7,'vieja','h',5432,'d','u','disable');",
            )
            .unwrap();
        for _ in 0..2 {
            let p = Store::open(&path).unwrap().profiles().unwrap();
            assert_eq!((p[0].id, p[0].name.as_str(), p[0].autoconnect), (7, "d en h", false));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn groups_connections_by_server() {
        let p = |host: &str, port, database: &str| Profile {
            host: host.into(),
            port,
            database: database.into(),
            ..Default::default()
        };
        let groups = by_server(&[p("b", 5432, "x"), p("A", 5433, "y"), p("a", 5433, "z")]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, (String::new(), "a".to_string(), 5433));
        assert_eq!(groups[0].1.len(), 2);
    }

    #[test]
    fn profiles_and_history_persist() {
        let path = std::env::temp_dir().join(format!("pgmrt-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        let mut p = Profile::default();
        p.id = store.save_profile(&p).unwrap();
        p.name = "postgres en localhost".into();
        assert_eq!(store.save_profile(&p).unwrap(), p.id);
        assert_eq!(store.setting("theme").unwrap(), None);
        store.set_setting("theme", "light").unwrap();
        store.set_setting("theme", "dark").unwrap();
        assert_eq!(store.setting("theme").unwrap().as_deref(), Some("dark"));
        store
            .add_history(&HistoryEntry {
                at: String::new(),
                connection: "prod".into(),
                database: "d".into(),
                sql: "alter role x password 'abc'".into(),
                millis: 1,
                rows: 0,
                error: Some("abc".into()),
            })
            .unwrap();
        for id in (1..=12).chain([5]) {
            store.add_recent(id).unwrap();
        }
        assert_eq!(store.recent().unwrap(), [5, 12, 11, 10, 9, 8, 7, 6, 4, 3]);
        store.delete_profile(12).unwrap();
        assert_eq!(store.recent().unwrap()[..2], [5, 11]);
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.profiles().unwrap(), vec![p]);
        let h = store.history("ROLE", 10).unwrap();
        assert!(!h[0].sql.contains("abc") && !h[0].error.as_ref().unwrap().contains("abc"));
        std::fs::remove_file(path).unwrap();
    }
}
