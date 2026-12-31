//! Actividad del servidor, mantenimiento, respaldos y demás herramientas.
use super::{DetailSection, Engine, EngineError};
use crate::admin;
use crate::i18n::{fill, tr};
use crate::catalog::{Object, ObjectKind};
use crate::db::{self, ResultSet, Session};
use crate::migrate::{self, Progress};
use crate::sql;
use crate::store::{self, HistoryEntry, Profile};
use crate::transfer::{self, Tool};
use crate::{analyze, compare, reports};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

type Result<T> = std::result::Result<T, EngineError>;

const SESSIONS: &str = "SELECT pid, usename AS usuario, datname AS base, application_name AS aplicacion, state AS estado,
       wait_event AS espera, array_to_string(pg_catalog.pg_blocking_pids(pid), ', ') AS bloqueada_por,
       date_trunc('second', now() - query_start)::text AS duracion, left(query, 500) AS consulta
  FROM pg_catalog.pg_stat_activity
 WHERE pid <> pg_catalog.pg_backend_pid() AND datname IS NOT NULL
 ORDER BY (state = 'active') DESC, query_start";

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum ServerReport {
    Activity,
    Sizes,
    Settings,
    Extensions,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NamedQuery {
    pub name: String,
    pub sql: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Found {
    pub category: String,
    pub object: Object,
    pub detail: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Comparison {
    pub changes: Vec<String>,
    /// Vacío si no hay nada que ejecutar.
    pub script: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ScriptReport {
    pub done: u64,
    pub errors: Vec<String>,
    pub committed: bool,
}

/// Avance de un archivo de script, consultable mientras se ejecuta.
#[derive(Default, uniffi::Object)]
pub struct ScriptProgress(Arc<Progress>);

#[uniffi::export]
impl ScriptProgress {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Default::default()
    }

    pub fn done(&self) -> u64 {
        self.0.done.load(Ordering::Relaxed) as u64
    }

    /// Se detiene al terminar la sentencia en curso.
    pub fn stop(&self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }
}

/// Consultas de análisis listas para abrir en una pestaña.
#[uniffi::export]
pub fn analysis_reports() -> Vec<NamedQuery> {
    analyze::REPORTS.iter().map(|(name, sql)| NamedQuery { name: tr(name).into(), sql: (*sql).into() }).collect()
}

#[uniffi::export]
pub fn new_object_templates() -> Vec<NamedQuery> {
    admin::TEMPLATES.iter().map(|(name, sql)| NamedQuery { name: tr(name).into(), sql: (*sql).into() }).collect()
}

/// Sentencias de un archivo; rechaza los que necesitan psql.
#[uniffi::export]
pub fn load_script(path: String) -> Result<Vec<String>> {
    let text = std::fs::read_to_string(path).map_err(anyhow::Error::from)?;
    Ok(migrate::script_statements(&text)?)
}

impl Engine {
    /// CREATE o DROP DATABASE desde una conexión aparte, anotado en el historial.
    fn on_server(&self, via: Profile, secrets_of: i64, statement: &str) -> Result<()> {
        let (password, ssh) = (store::load_password(secrets_of)?, store::load_ssh_secret(secrets_of)?);
        let (connection, database) = (via.name.clone(), via.database.clone());
        let done = self.runtime.block_on(async {
            let session = Session::open(via, password, ssh).await?;
            session.meta.batch_execute(statement).await.map_err(db::describe)
        });
        super::lock(&self.store).add_history(&HistoryEntry {
            at: String::new(),
            connection,
            database,
            sql: format!("{statement};"),
            millis: 0,
            rows: 0,
            error: done.as_ref().err().map(|e| format!("{e:#}")),
        })?;
        Ok(done?)
    }
}

fn section(set: ResultSet, title: String) -> DetailSection {
    let rows = set.rows.into_iter().map(|r| r.into_iter().map(Option::unwrap_or_default).collect()).collect();
    DetailSection { title, columns: set.columns, rows }
}

#[uniffi::export]
impl Engine {
    /// Con `register` queda además registrada, y devuelve su identificador.
    pub fn create_database(&self, via: i64, name: String, register: bool) -> Result<Option<i64>> {
        let profile = self.profile(via)?;
        self.on_server(profile.clone(), via, &format!("CREATE DATABASE {}", sql::ident(&name)))?;
        if !register {
            return Ok(None);
        }
        let new = Profile { id: 0, database: name, autoconnect: false, ..profile };
        Ok(Some(self.save_profile_from(new, String::new(), String::new(), via)?))
    }

    /// Borra la base de esta conexión y todos sus registros.
    pub fn drop_database(&self, id: i64) -> Result<()> {
        let profile = self.profile(id)?;
        let (key, database) = (profile.server_key(), profile.database.clone());
        let registered: Vec<i64> = self
            .profiles()?
            .iter()
            .filter(|p| p.server_key() == key && p.database == database)
            .map(|p| p.id)
            .collect();
        for &other in &registered {
            self.disconnect(other);
        }
        // No se puede eliminar la base a la que se está conectado.
        let via = if database == "postgres" { "template1" } else { "postgres" };
        let statement = format!("DROP DATABASE {}", sql::ident(&database));
        self.on_server(Profile { database: via.into(), ..profile }, id, &statement)?;
        for other in registered {
            self.delete_profile(other)?;
        }
        Ok(())
    }

    /// Los objetos de todos los esquemas, para el buscador de acciones.
    pub fn all_objects(&self, id: i64) -> Vec<Object> {
        let index = super::lock(&self.symbols).get(&id).cloned();
        index.map_or_else(Vec::new, |i| i.objects().map(|(o, _)| o.clone()).collect())
    }

    /// Cada resultado del informe, en una conexión aparte del editor.
    pub fn server_report(&self, id: i64, kind: ServerReport) -> Result<Vec<DetailSection>> {
        let session = self.open_session(id)?;
        let query = match kind {
            ServerReport::Activity => SESSIONS,
            ServerReport::Sizes => reports::SIZES,
            ServerReport::Settings => reports::SETTINGS,
            ServerReport::Extensions => reports::EXTENSIONS,
        };
        let sets = self.runtime.block_on(async {
            let client = session.extra_connection().await?;
            db::run(&client, query, usize::MAX).await
        })?;
        Ok(sets.into_iter().enumerate().map(|(i, set)| section(set, fill(tr("Resultado {}"), &[&(i + 1)]))).collect())
    }

    /// Sentencias como VACUUM, que no admiten ir dentro de una transacción.
    pub fn run_maintenance(&self, id: i64, statements: Vec<String>) -> Result<()> {
        let session = self.open_session(id)?;
        let profile = self.profile(id)?;
        let done = self.runtime.block_on(async {
            let client = session.extra_connection().await?;
            for statement in &statements {
                client.batch_execute(statement).await.map_err(db::describe)?;
            }
            anyhow::Ok(())
        });
        super::lock(&self.store).add_history(&HistoryEntry {
            at: String::new(),
            connection: profile.name,
            database: profile.database,
            sql: statements.join(";\n") + ";",
            millis: 0,
            rows: 0,
            error: done.as_ref().err().map(|e| format!("{e:#}")),
        })?;
        Ok(done?)
    }

    pub fn backup(&self, id: i64, path: String) -> Result<String> {
        let session = self.open_session(id)?;
        Ok(self.runtime.block_on(transfer::run_tool(&session, Tool::Backup, Path::new(&path)))?)
    }

    pub fn restore(&self, id: i64, path: String) -> Result<String> {
        let session = self.open_session(id)?;
        let done = self.runtime.block_on(transfer::run_tool(&session, Tool::Restore, Path::new(&path)))?;
        self.load_symbols(id);
        Ok(done)
    }

    /// Nombres, comentarios y código de vistas y funciones.
    pub fn search_database(&self, id: i64, text: String) -> Result<Vec<Found>> {
        let session = self.open_session(id)?;
        let query = reports::search(text.trim(), session.version);
        let mut sets = self.runtime.block_on(async {
            let client = session.extra_connection().await?;
            db::run(&client, &query, 500).await
        })?;
        let rows = sets.pop().map(|s| s.rows).unwrap_or_default();
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let cell = |i: usize| row.get(i).cloned().flatten().unwrap_or_default();
                let object = Object {
                    schema: cell(1),
                    name: cell(2),
                    kind: ObjectKind::from_code(&cell(5)),
                    oid: cell(4).parse().ok()?,
                    flavor: Default::default(),
                };
                Some(Found { category: cell(0), object, detail: cell(3) })
            })
            .collect())
    }

    /// Lo que habría que hacer en `target` para que quede como `source`.
    pub fn compare_databases(&self, source: i64, target: i64) -> Result<Comparison> {
        let (from, to) = (self.open_session(source)?, self.open_session(target)?);
        let diff = self.runtime.block_on(async {
            let a = compare::load(&from.extra_connection().await?, from.version).await?;
            let b = compare::load(&to.extra_connection().await?, to.version).await?;
            anyhow::Ok(compare::diff(&a, &b))
        })?;
        Ok(Comparison { changes: diff.changes, script: diff.script })
    }

    pub fn run_script(
        &self,
        id: i64,
        statements: Vec<String>,
        atomic: bool,
        stop_on_error: bool,
        progress: Arc<ScriptProgress>,
    ) -> Result<ScriptReport> {
        let session = self.open_session(id)?;
        let report = self.runtime.block_on(async {
            let client = session.extra_connection().await?;
            migrate::run_statements(&client, &statements, atomic, stop_on_error, progress.0.clone()).await
        })?;
        self.load_symbols(id);
        Ok(ScriptReport { done: report.done as u64, errors: report.errors, committed: report.committed })
    }

    /// Copia columnas, claves, índices y filas a otra conexión abierta.
    pub fn copy_table(&self, from: i64, to: i64, schema: String, name: String, append: bool) -> Result<String> {
        let (source, target) = (self.open_session(from)?, self.open_session(to)?);
        let done = self.runtime.block_on(migrate::copy_table(&source, &target, &schema, &name, append))?;
        self.load_symbols(to);
        Ok(done)
    }
}
