//! API común de las interfaces nativas (SwiftUI por UniFFI y Slint en Rust).
//! Los métodos bloquean: la interfaz debe llamarlos fuera de su hilo.
use crate::i18n::{fill, tr};
mod registry;
mod tools;

use crate::admin::{self, ColumnEdit, Database, Grant, Role};
use crate::catalog::{self, Column, Object, SelectSpec};
use crate::complete;
use crate::diagram;
use crate::config::{Config, Parts};
use crate::db::Session;
use crate::excel;
use crate::analyze;
use crate::favorites::{self, Favorite};
use crate::params;
use crate::highlight::{self, Paint};
use crate::result::{self, Edit, Meta};
use crate::routine;
use crate::sequence::{self, SequenceProps};
use crate::symbols::{self, Index};
use crate::view::{self, Agg, Line};
use crate::templates::{Case, Template, Templates};
use crate::sql;
use crate::transfer;
use crate::xml;
use crate::store::{self, HistoryEntry, Profile, SavedTab, Store};
use anyhow::Context as _;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum EngineError {
    #[error("{message}")]
    Failed { message: String },
}

impl From<anyhow::Error> for EngineError {
    fn from(e: anyhow::Error) -> Self {
        Self::Failed { message: format!("{e:#}") }
    }
}

type Result<T> = std::result::Result<T, EngineError>;

#[derive(Debug, Clone, uniffi::Record)]
pub struct ResultGrid {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    /// Filas devueltas o afectadas; puede superar a las cargadas.
    pub count: u64,
    /// Tipo de cada columna, para alinear y mostrar las casillas.
    pub kinds: Vec<ColumnKind>,
    /// Qué columnas se pueden escribir; vacío si el resultado es de solo lectura.
    pub editable: Vec<bool>,
    /// Por qué no se puede editar.
    pub read_only: String,
    /// Identifica la tabla de origen al editar o exportar.
    pub handle: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum ColumnKind {
    Text,
    Number,
    Bool,
}

/// Un valor nuevo de una columna.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Cell {
    pub column: u32,
    pub value: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Suggestion {
    /// Lo que se ve y lo que se escribe.
    pub label: String,
    pub insert: String,
    pub detail: String,
    /// Cuántos caracteres retrocede el cursor (queda entre paréntesis).
    pub back: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Suggestions {
    /// Lo ya escrito, que la opción elegida sustituye.
    pub prefix: String,
    pub items: Vec<Suggestion>,
}

/// Cambio que aplica una plantilla de teclado junto al cursor.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Expansion {
    /// Caracteres que se borran antes del cursor.
    pub remove: u32,
    pub insert: String,
    pub back: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum SqlColor {
    Plain,
    Keyword,
    Type,
    Function,
    Operator,
    Str,
    Number,
    Comment,
}

/// Trozo coloreado; las posiciones van en unidades UTF-16.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Span {
    pub start: u32,
    pub length: u32,
    pub color: SqlColor,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct XmlView {
    pub text: String,
    pub spans: Vec<Span>,
}

/// Una pestaña de la ficha de un objeto, como tabla.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DetailSection {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Execution {
    pub results: Vec<ResultGrid>,
    /// Avisos del servidor y resumen o error, para mostrar bajo el editor.
    pub messages: String,
    pub failed: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Description {
    pub columns: Vec<Column>,
    pub ddl: String,
    /// Claves foráneas, restricciones, índices, disparadores y dependencias.
    pub sections: Vec<DetailSection>,
    /// Consulta para ver los datos, si el objeto tiene filas.
    pub data_query: Option<String>,
    /// Todas sus filas, para exportarlas.
    pub export_query: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum GroupAgg {
    Count,
    Sum,
    Avg,
    Min,
    Max,
}

impl From<GroupAgg> for Agg {
    fn from(a: GroupAgg) -> Self {
        match a {
            GroupAgg::Count => Agg::Count,
            GroupAgg::Sum => Agg::Sum,
            GroupAgg::Avg => Agg::Avg,
            GroupAgg::Min => Agg::Min,
            GroupAgg::Max => Agg::Max,
        }
    }
}

/// Un total pedido sobre una columna.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TotalRequest {
    pub column: u32,
    pub kind: GroupAgg,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Arrangement {
    pub sort_column: Option<u32>,
    pub sort_ascending: bool,
    pub groups: Vec<u32>,
    pub totals: Vec<TotalRequest>,
    /// Clave del grupo abierto; los demás quedan cerrados.
    pub open: String,
    pub groups_descending: bool,
}

/// Una línea de la rejilla: la cabecera de un grupo o una fila de datos.
#[derive(Debug, Clone, uniffi::Record)]
pub struct GridLine {
    pub is_group: bool,
    pub row: u32,
    pub depth: u32,
    pub column: u32,
    pub value: Option<String>,
    pub key: String,
    /// La clave del grupo que lo contiene.
    pub parent: String,
    pub count: u64,
    pub open: bool,
    pub totals: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Arranged {
    pub lines: Vec<GridLine>,
    pub totals: String,
}

/// Ordena, agrupa y totaliza filas ya cargadas.
#[uniffi::export]
pub fn arrange(columns: Vec<String>, rows: Vec<Vec<Option<String>>>, how: Arrangement) -> Arranged {
    let options = view::Options {
        sort: how.sort_column.map(|c| (c as usize, how.sort_ascending)),
        groups: how.groups.iter().map(|&c| c as usize).collect(),
        totals: how.totals.iter().map(|t| (t.column as usize, t.kind.into())).collect(),
        open: how.open,
        groups_descending: how.groups_descending,
        ..Default::default()
    };
    let built = view::build(&rows, &options);
    let summary = |totals: &[(usize, Agg, String)]| {
        let part = |(c, a, v): &(usize, Agg, String)| {
            format!("{} de {}: {v}", a.label(), columns.get(*c).map_or("?", String::as_str))
        };
        totals.iter().map(part).collect::<Vec<_>>().join("  ·  ")
    };
    let lines = built
        .lines
        .iter()
        .map(|line| match line {
            Line::Row(i) => GridLine {
                is_group: false,
                row: *i as u32,
                depth: options.groups.len() as u32,
                column: 0,
                value: None,
                key: String::new(),
                parent: String::new(),
                count: 0,
                open: false,
                totals: String::new(),
            },
            Line::Group { depth, column, value, key, count, totals } => GridLine {
                is_group: true,
                row: 0,
                depth: *depth as u32,
                column: *column as u32,
                value: value.clone(),
                key: key.clone(),
                parent: view::parent(key).to_string(),
                count: *count as u64,
                open: view::is_open(&options.open, key),
                totals: summary(totals),
            },
        })
        .collect();
    Arranged { lines, totals: summary(&built.totals) }
}

/// Qué partes de un archivo de configuración se importan.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ImportParts {
    pub connections: bool,
    pub templates: bool,
    pub favorites: bool,
    pub settings: bool,
    pub queries: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ImportPreview {
    pub connections: u64,
    /// Cuántas ya están registradas.
    pub existing: u64,
    pub templates: u64,
    pub favorites: u64,
    pub queries: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Imported {
    pub message: String,
    /// Consultas que hay que abrir en pestañas.
    pub tabs: Vec<SavedTab>,
    /// Conexiones nuevas, que aún no tienen contraseña.
    pub added: Vec<i64>,
}

fn read_config(path: &str) -> anyhow::Result<Config> {
    let bytes = std::fs::read(path).with_context(|| fill(tr("No se pudo leer {}"), &[&path]))?;
    Config::read(&bytes)
}

/// Un objeto nombrado en el SQL; posiciones en unidades UTF-16.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ObjectReference {
    pub start: u32,
    pub length: u32,
    pub object: Object,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CompileResult {
    pub ok: bool,
    pub message: String,
    /// Línea del error, desde 1; 0 si el servidor no la indica.
    pub line: u32,
}

/// Los roles de un servidor y quién puede entrar en cada base.
#[derive(Debug, Clone, uniffi::Record)]
pub struct UserList {
    pub roles: Vec<Role>,
    pub databases: Vec<Database>,
}

/// SQL que crea o modifica un rol, con sus accesos; `old` vacío es uno nuevo.
#[uniffi::export]
pub fn role_changes(old: Option<Role>, new: Role, password: String, databases: Vec<Database>, access: Vec<String>) -> Vec<String> {
    let old_name = old.as_ref().map_or("", |o| o.name.as_str());
    let mut statements = admin::save_role(old.as_ref(), &new, &password);
    statements.extend(admin::database_access(&databases, new.name.trim(), old_name, &access));
    statements
}

#[uniffi::export]
pub fn drop_role_sql(name: String) -> String {
    format!("DROP ROLE {}", sql::ident(&name))
}

#[uniffi::export]
pub fn reassign_sql(from: String, to: String) -> String {
    format!("REASSIGN OWNED BY {} TO {}", sql::ident(&from), sql::ident(&to))
}

#[uniffi::export]
pub fn grant_changes(schema: String, table: String, role: String, before: Vec<String>, after: Vec<String>) -> Vec<String> {
    admin::grants(&schema, &table, &role, &before, &after)
}

#[uniffi::export]
pub fn privilege_names() -> Vec<String> {
    admin::PRIVILEGES.map(str::to_string).to_vec()
}

/// El SQL sin contraseñas, para mostrarlo.
#[uniffi::export]
pub fn redact_sql(text: String) -> String {
    sql::redact(&text)
}

/// Las hojas de un libro; vacío si el archivo es de texto (CSV).
#[uniffi::export]
pub fn sheet_names(path: String) -> Result<Vec<String>> {
    let file = PathBuf::from(path);
    if !excel::is_spreadsheet(&file) {
        return Ok(Vec::new());
    }
    Ok(excel::sheet_names(&file).context(tr("No se pudo leer el libro"))?)
}

/// El valor que se da a un `:parámetro`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ParamValue {
    pub name: String,
    pub text: String,
    pub null: bool,
    /// Se inserta tal cual, sin comillas.
    pub raw: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PlanStep {
    pub depth: u32,
    pub text: String,
    pub warnings: Vec<String>,
}

#[uniffi::export]
pub fn parameter_names(text: String) -> Vec<String> {
    params::names(&text)
}

#[uniffi::export]
pub fn apply_parameters(text: String, values: Vec<ParamValue>) -> String {
    let values = values
        .into_iter()
        .map(|v| (v.name, params::Value { text: v.text, null: v.null, raw: v.raw }))
        .collect();
    params::apply(&text, &values)
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TemplateItem {
    pub abbreviation: String,
    pub expansion: String,
    pub active: bool,
}

/// Cómo se escriben las letras al insertar una plantilla.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum LetterCase {
    AsIs,
    Upper,
    Lower,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TemplateSet {
    pub list: Vec<TemplateItem>,
    pub letters: LetterCase,
}

impl From<Templates> for TemplateSet {
    fn from(t: Templates) -> Self {
        let list = t.list.into_iter();
        Self {
            list: list.map(|x| TemplateItem { abbreviation: x.abbreviation, expansion: x.expansion, active: x.active }).collect(),
            letters: match t.case {
                Case::AsIs => LetterCase::AsIs,
                Case::Upper => LetterCase::Upper,
                Case::Lower => LetterCase::Lower,
            },
        }
    }
}

impl From<TemplateSet> for Templates {
    fn from(t: TemplateSet) -> Self {
        let list = t.list.into_iter();
        Self {
            list: list.map(|x| Template { abbreviation: x.abbreviation, expansion: x.expansion, active: x.active }).collect(),
            case: match t.letters {
                LetterCase::AsIs => Case::AsIs,
                LetterCase::Upper => Case::Upper,
                LetterCase::Lower => Case::Lower,
            },
        }
    }
}

/// Sentencias para crear la tabla o, si `existing` la nombra, para modificarla.
#[uniffi::export]
pub fn table_script(schema: String, existing: Option<String>, name: String, columns: Vec<ColumnEdit>) -> Vec<String> {
    match existing {
        Some(table) => admin::alter_table(&schema, &table, &name, &columns),
        None => admin::create_table(schema.trim(), name.trim(), &columns),
    }
}

/// Color elegido para el servidor y para la base de una conexión.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ColorMark {
    pub id: i64,
    pub server: Option<u32>,
    pub database: Option<u32>,
}

/// Las mismas claves que guarda la versión egui.
fn color_keys(p: &Profile) -> (String, String) {
    let key = p.server_key();
    let server = format!("{}|{}|{}", key.0, key.1, key.2);
    let database = format!("{server}|{}", p.database);
    (server, database)
}

#[uniffi::export]
pub fn default_templates() -> TemplateSet {
    Templates::default().into()
}

#[derive(uniffi::Object)]
pub struct Engine {
    runtime: tokio::runtime::Runtime,
    store: Mutex<Store>,
    sessions: Mutex<HashMap<i64, Session>>,
    /// Nombres de cada base, para autocompletar.
    symbols: Mutex<HashMap<i64, Arc<Index>>>,
    /// Origen de cada resultado entregado.
    metas: Mutex<HashMap<u64, Arc<Meta>>>,
    next_handle: std::sync::atomic::AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// La carpeta de datos de la aplicación; `PGMRT_DATA_DIR` la sustituye.
fn data_dir() -> anyhow::Result<PathBuf> {
    match std::env::var_os("PGMRT_DATA_DIR") {
        Some(dir) => Ok(dir.into()),
        None => Ok(directories::ProjectDirs::from("", "", "PgManagerRT")
            .context(tr("Sin carpeta de usuario"))?
            .data_dir()
            .to_path_buf()),
    }
}

/// Si el ejecutable se lanzó como `SSH_ASKPASS`, responde y devuelve `true`.
/// Toda interfaz debe llamarlo antes de abrir ventanas.
#[uniffi::export]
pub fn answer_askpass() -> bool {
    crate::tunnel::answer_askpass()
}

#[uniffi::export]
pub fn format_sql(text: String) -> String {
    crate::format::format(&text)
}

/// Los datos iniciales de un registro nuevo.
#[uniffi::export]
pub fn new_profile() -> Profile {
    Profile::default()
}

#[uniffi::export]
impl Engine {
    #[uniffi::constructor]
    pub fn open() -> Result<Arc<Self>> {
        let store = Store::open(&data_dir()?.join("pgmanagerrt.db"))?;
        let runtime = tokio::runtime::Runtime::new().map_err(anyhow::Error::from)?;
        Ok(Arc::new(Self {
            runtime,
            store: Mutex::new(store),
            sessions: Default::default(),
            symbols: Default::default(),
            metas: Default::default(),
            next_handle: 1.into(),
        }))
    }

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        Ok(lock(&self.store).profiles()?)
    }

    pub fn recent(&self) -> Result<Vec<i64>> {
        Ok(lock(&self.store).recent()?)
    }

    pub fn connected(&self) -> Vec<i64> {
        lock(&self.sessions).keys().copied().collect()
    }

    /// Guarda el registro. Una contraseña vacía deja la que hubiera.
    pub fn save_profile(&self, profile: Profile, password: String, ssh_secret: String) -> Result<i64> {
        let mut profile = profile;
        let id = {
            let store = lock(&self.store);
            let id = store.save_profile(&profile)?;
            profile.id = id;
            // El alias del servidor es común a todas sus bases.
            store.set_host_alias(&profile)?;
            id
        };
        if !password.is_empty() {
            store::save_password(id, &password)?;
        }
        if !ssh_secret.is_empty() {
            store::save_ssh_secret(id, &ssh_secret)?;
        }
        Ok(id)
    }

    /// Como `save_profile`; sin contraseña copia la del registro `source`.
    pub fn save_profile_from(&self, profile: Profile, password: String, ssh_secret: String, source: i64) -> Result<i64> {
        let password = if password.is_empty() && source != 0 { store::load_password(source)? } else { password };
        let ssh = if ssh_secret.is_empty() && source != 0 { store::load_ssh_secret(source)? } else { ssh_secret };
        self.save_profile(profile, password, ssh)
    }

    pub fn delete_profile(&self, id: i64) -> Result<()> {
        self.disconnect(id);
        store::save_password(id, "")?;
        store::save_ssh_secret(id, "")?;
        Ok(lock(&self.store).delete_profile(id)?)
    }

    /// Las bases de un servidor, para registrarlo completo. Una contraseña
    /// vacía usa la guardada del registro de partida.
    pub fn server_databases(&self, profile: Profile, password: String, ssh_secret: String) -> Result<Vec<String>> {
        let password = if password.is_empty() && profile.id != 0 { store::load_password(profile.id)? } else { password };
        let ssh = if ssh_secret.is_empty() && profile.id != 0 { store::load_ssh_secret(profile.id)? } else { ssh_secret };
        let names = self.runtime.block_on(async {
            let session = Session::open(profile, password, ssh).await?;
            catalog::databases(&session.meta).await
        })?;
        Ok(names)
    }

    /// Escribe toda la configuración (sin contraseñas) en un archivo.
    pub fn export_config(&self, path: String) -> Result<()> {
        let text = Config::current(&lock(&self.store))?.to_json()?;
        std::fs::write(&path, text).map_err(anyhow::Error::from)?;
        Ok(())
    }

    /// Lo que trae un archivo propio o el `.reg` de la aplicación anterior.
    pub fn preview_config(&self, path: String) -> Result<ImportPreview> {
        let config = read_config(&path)?;
        let saved = self.profiles()?;
        Ok(ImportPreview {
            connections: config.connections.len() as u64,
            existing: config.already_saved(&saved) as u64,
            templates: config.templates.as_ref().map_or(0, |t| t.list.len()) as u64,
            favorites: config.favorites.len() as u64,
            queries: config.queries.len() as u64,
            notes: config.notes,
        })
    }

    /// Añade lo del archivo sin reemplazar lo que ya hay.
    pub fn import_config(&self, path: String, parts: ImportParts) -> Result<Imported> {
        let config = read_config(&path)?;
        let parts = Parts {
            connections: parts.connections,
            templates: parts.templates,
            favorites: parts.favorites,
            settings: parts.settings,
            queries: parts.queries,
        };
        let summary = config.apply(&lock(&self.store), parts)?;
        let message = fill(tr("Importado: {} conexiones nuevas ({} ya estaban), {} consultas, {} plantillas, {} favoritos"), &[&summary.added.len(), &summary.existing, &summary.queries.len(), &summary.templates, &summary.favorites]);
        let added = summary.added.clone();
        let tabs = summary.queries.into_iter().map(|(title, sql, conn)| SavedTab { title, sql, conn, active: false });
        Ok(Imported { message, tabs: tabs.collect(), added })
    }

    /// Abre la conexión y devuelve la versión del servidor.
    pub fn connect(&self, id: i64) -> Result<String> {
        if let Some(session) = self.session(id) {
            return Ok(session.version_text());
        }
        let profile = self.profile(id)?;
        let (password, ssh) = (store::load_password(id)?, store::load_ssh_secret(id)?);
        let session = self.runtime.block_on(Session::open(profile, password, ssh))?;
        let version = session.version_text();
        lock(&self.sessions).insert(id, session);
        lock(&self.store).add_recent(id)?;
        self.load_symbols(id);
        Ok(version)
    }

    pub fn disconnect(&self, id: i64) {
        lock(&self.sessions).remove(&id);
        lock(&self.symbols).remove(&id);
    }

    pub fn schemas(&self, id: i64) -> Result<Vec<String>> {
        let s = self.open_session(id)?;
        Ok(self.runtime.block_on(catalog::schemas(&s.meta))?)
    }

    pub fn objects(&self, id: i64, schema: String) -> Result<Vec<Object>> {
        let s = self.open_session(id)?;
        Ok(self.runtime.block_on(catalog::objects(&s.meta, &schema, s.version))?)
    }

    pub fn describe(&self, id: i64, object: Object) -> Result<Description> {
        let s = self.open_session(id)?;
        let limit = self.profile(id)?.row_limit;
        let d = self.runtime.block_on(catalog::details(&s.meta, object, s.version))?;
        let data_query = d.object.kind.has_rows().then(|| {
            d.select(&SelectSpec { limit: (limit > 0).then_some(limit), ..Default::default() })
        });
        let export_query = d.object.kind.has_rows().then(|| d.select(&SelectSpec::default()));
        Ok(Description { sections: sections(&d), columns: d.columns, ddl: d.ddl, data_query, export_query })
    }

    /// Ejecuta una o varias sentencias y las anota en el historial.
    pub fn execute(&self, id: i64, statement: String) -> Result<Execution> {
        self.run(id, statement, true)
    }

    /// Como `execute`, para las consultas que genera la aplicación.
    pub fn preview(&self, id: i64, statement: String) -> Result<Execution> {
        self.run(id, statement, false)
    }

    /// Guarda los cambios de una fila y devuelve cómo quedó en el servidor.
    pub fn update_row(&self, id: i64, handle: u64, row: Vec<Option<String>>, changes: Vec<Cell>) -> Result<Vec<Option<String>>> {
        let values = changes.into_iter().map(|c| (c.column as usize, c.value)).collect();
        self.change(id, handle, row, Edit::Update(0, values))
    }

    /// Inserta una fila; las columnas ausentes toman su valor por defecto.
    pub fn insert_row(&self, id: i64, handle: u64, values: Vec<Cell>) -> Result<Vec<Option<String>>> {
        let meta = self.meta(handle)?;
        let width = meta.kinds.len();
        let values: BTreeMap<_, _> = values.into_iter().map(|c| (c.column as usize, c.value)).collect();
        self.change(id, handle, vec![None; width], Edit::Insert(values))
    }

    pub fn delete_row(&self, id: i64, handle: u64, row: Vec<Option<String>>) -> Result<()> {
        self.change(id, handle, row, Edit::Delete(0))?;
        Ok(())
    }

    /// Vuelve a leer una fila por su clave primaria.
    pub fn reload_row(&self, id: i64, handle: u64, row: Vec<Option<String>>) -> Result<Vec<Option<String>>> {
        self.change(id, handle, row, Edit::Reload(0))
    }

    /// Guarda en `.xlsx`, `.csv` o `.sql` (según la extensión).
    pub fn export(&self, path: String, columns: Vec<String>, rows: Vec<Vec<Option<String>>>, handle: u64) -> Result<()> {
        let path = PathBuf::from(path);
        let headers: Vec<&str> = columns.iter().map(String::as_str).collect();
        let cells: Vec<Vec<Option<&str>>> = rows.iter().map(|r| r.iter().map(Option::as_deref).collect()).collect();
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
        match extension.as_str() {
            "xlsx" => excel::write_xlsx(&path, &headers, &cells)?,
            "sql" => {
                let meta = self.meta(handle).ok();
                let table = meta.as_ref().and_then(|m| m.source.as_ref()).map(|s| format!("{}.{}", s.schema, s.table));
                let text = excel::to_inserts(table.as_deref().unwrap_or("tabla"), &headers, &cells);
                std::fs::write(&path, text).map_err(anyhow::Error::from)?;
            }
            _ => std::fs::write(&path, excel::to_csv(&columns, &rows)).map_err(anyhow::Error::from)?,
        }
        Ok(())
    }

    /// Columnas tras un punto o, con `list`, objetos de la base (Ctrl+Espacio).
    pub fn complete(&self, id: i64, before: String, after: String, list: bool) -> Option<Suggestions> {
        let index = lock(&self.symbols).get(&id).cloned()?;
        let text = format!("{before}{after}");
        let found = complete::suggest(&text, before.len(), &index, list)?;
        let prefix = before.get(found.start..)?.to_string();
        let mut items = Vec::new();
        if found.all {
            items.push(Suggestion { label: "<TODAS>".into(), insert: "*".into(), detail: String::new(), back: 0 });
        }
        for c in found.columns {
            let back = u32::from(found.objects && c.name.ends_with("()") && !c.data_type.ends_with("()"));
            let insert = if found.ready { c.name.clone() } else { complete::written(&c.name) };
            let detail = format!("{} {}", c.data_type, c.mark).trim().to_string();
            items.push(Suggestion { label: c.name, insert, detail, back });
        }
        Some(Suggestions { prefix, items })
    }

    /// Los objetos de la base que se nombran en el texto, para subrayarlos.
    pub fn references(&self, id: i64, text: String) -> Vec<ObjectReference> {
        let Some(index) = lock(&self.symbols).get(&id).cloned() else { return Vec::new() };
        let units = |part: &str| part.encode_utf16().count() as u32;
        let found = index.references(&text);
        found
            .into_iter()
            .filter_map(|r| {
                let start = units(text.get(..r.range.start)?);
                Some(ObjectReference { start, length: units(text.get(r.range)?), object: r.object.clone() })
            })
            .collect()
    }

    /// Prueba una función en una transacción; solo se guarda con `commit`.
    /// `loaded` es su definición tal como se leyó.
    pub fn compile_routine(&self, id: i64, oid: u32, loaded: String, text: String, commit: bool) -> Result<CompileResult> {
        let session = self.open_session(id)?;
        let loaded = routine::Loaded { oid, definition: loaded };
        let outcome = self.runtime.block_on(routine::compile(session, &text, &loaded, commit));
        let result = match outcome {
            Ok(done) => {
                let mut message = if commit { tr("Función guardada") } else { tr("Sintaxis correcta; no se guardó nada") }.to_string();
                if done.another {
                    message += tr(". Cambió el nombre o los argumentos: es otra función y la original se conserva");
                }
                for notice in done.notices {
                    message += "\n";
                    message += &notice;
                }
                CompileResult { ok: true, message, line: 0 }
            }
            Err(f) => CompileResult { ok: false, message: f.message, line: f.line.unwrap_or(0) as u32 },
        };
        if commit && result.ok {
            self.load_symbols(id);
        }
        Ok(result)
    }

    pub fn load_sequence(&self, id: i64, oid: u32) -> Result<SequenceProps> {
        let s = self.open_session(id)?;
        Ok(self.runtime.block_on(sequence::load(&s.meta, oid))?)
    }

    /// Las sentencias que llevan de `before` a `after`, para revisarlas.
    pub fn sequence_changes(&self, before: SequenceProps, after: SequenceProps) -> Result<Vec<String>> {
        Ok(after.changes(&before)?)
    }

    /// Ejecuta los cambios de estructura en una sola transacción.
    pub fn apply_changes(&self, id: i64, statements: Vec<String>) -> Result<()> {
        let session = self.open_session(id)?;
        let profile = self.profile(id)?;
        let script = format!("BEGIN;\n{};\nCOMMIT;", statements.join(";\n"));
        let done = self.runtime.block_on(async {
            let client = session.extra_connection().await?;
            client.batch_execute(&script).await.map_err(crate::db::describe)
        });
        // El historial omite las contraseñas.
        lock(&self.store).add_history(&HistoryEntry {
            at: String::new(),
            connection: profile.name,
            database: profile.database,
            sql: statements.join(";\n") + ";",
            millis: 0,
            rows: 0,
            error: done.as_ref().err().map(|e| format!("{e:#}")),
        })?;
        done?;
        self.load_symbols(id);
        Ok(())
    }

    pub fn users(&self, id: i64) -> Result<UserList> {
        let s = self.open_session(id)?;
        Ok(self.runtime.block_on(async {
            anyhow::Ok(UserList { roles: admin::roles(&s).await?, databases: admin::databases(&s).await? })
        })?)
    }

    pub fn table_grants(&self, id: i64, oid: u32) -> Result<Vec<Grant>> {
        let s = self.open_session(id)?;
        Ok(self.runtime.block_on(admin::table_grants(&s, oid))?)
    }

    /// Carga un CSV (con `delimiter`) o una hoja de cálculo; todo o nada.
    pub fn import_file(&self, id: i64, schema: String, table: String, path: String, sheet: String, delimiter: String) -> Result<u64> {
        let session = self.open_session(id)?;
        let file = PathBuf::from(path);
        let delimiter = delimiter.bytes().next().unwrap_or(b',');
        Ok(self.runtime.block_on(async {
            if excel::is_spreadsheet(&file) {
                transfer::import_sheet(&session, &schema, &table, &file, &sheet).await
            } else {
                transfer::import_csv(&session, &schema, &table, &file, delimiter).await
            }
        })?)
    }

    /// EXPLAIN; con `execute` la sentencia se ejecuta y luego se revierte.
    pub fn explain(&self, id: i64, statement: String, execute: bool) -> Result<Vec<PlanStep>> {
        let session = self.open_session(id)?;
        let lines = self.runtime.block_on(analyze::explain(&session, &statement, execute))?;
        Ok(lines
            .into_iter()
            .map(|l| PlanStep { depth: l.depth as u32, text: l.text, warnings: l.warnings })
            .collect())
    }

    pub fn favorites(&self) -> Result<Vec<Favorite>> {
        let saved = lock(&self.store).setting("favorites")?;
        Ok(saved.map(|s| favorites::from_json(&s)).unwrap_or_default())
    }

    /// Guarda o sustituye la del mismo nombre y devuelve la lista.
    pub fn save_favorite(&self, name: String, text: String) -> Result<Vec<Favorite>> {
        let mut list = self.favorites()?;
        favorites::put(&mut list, Favorite { name, sql: text });
        lock(&self.store).set_setting("favorites", &favorites::to_json(&list))?;
        self.favorites()
    }

    pub fn delete_favorite(&self, name: String) -> Result<Vec<Favorite>> {
        let mut list = self.favorites()?;
        list.retain(|f| f.name != name);
        lock(&self.store).set_setting("favorites", &favorites::to_json(&list))?;
        Ok(list)
    }

    /// Tras cambiar tablas, el autocompletado vuelve a leer los nombres.
    pub fn reload_symbols(&self, id: i64) {
        self.load_symbols(id);
    }

    pub fn color_marks(&self) -> Result<Vec<ColorMark>> {
        let colors = self.colors()?;
        let profiles = self.profiles()?;
        Ok(profiles
            .iter()
            .map(|p| {
                let (server, database) = color_keys(p);
                ColorMark { id: p.id, server: colors.get(&server).copied(), database: colors.get(&database).copied() }
            })
            .collect())
    }

    /// Colorea las bases indicadas o sus servidores; `None` quita el color.
    pub fn set_color(&self, ids: Vec<i64>, whole_server: bool, choice: Option<u32>) -> Result<()> {
        let mut colors = self.colors()?;
        for id in ids {
            let (server, database) = color_keys(&self.profile(id)?);
            let key = if whole_server { server } else { database };
            match choice {
                Some(i) => colors.insert(key, i),
                None => colors.remove(&key),
            };
        }
        let json = serde_json::to_string(&colors).map_err(anyhow::Error::from)?;
        lock(&self.store).set_setting("colors", &json)?;
        Ok(())
    }

    pub fn templates(&self) -> Result<TemplateSet> {
        let saved = lock(&self.store).setting("templates")?;
        Ok(saved.and_then(|s| Templates::from_json(&s)).unwrap_or_default().into())
    }

    pub fn save_templates(&self, templates: TemplateSet) -> Result<()> {
        lock(&self.store).set_setting("templates", &Templates::from(templates).to_json())?;
        Ok(())
    }

    /// Exporta una consulta sin límite de filas; el formato sale de la extensión.
    pub fn export_query(&self, id: i64, query: String, path: String) -> Result<()> {
        let session = self.open_session(id)?;
        Ok(self.runtime.block_on(transfer::export_query(&session, &query, std::path::Path::new(&path)))?)
    }

    /// Plantilla de teclado, tras escribir un espacio al final de `before`.
    pub fn expand(&self, before: String, after: String) -> Option<Expansion> {
        let saved = lock(&self.store).setting("templates").ok().flatten();
        let templates = saved.and_then(|s| Templates::from_json(&s)).unwrap_or_default();
        let text = format!("{before}{after}");
        let now = || lock(&self.store).now();
        let (new, cursor) = templates.expand(&text, before.len(), &now)?;
        let inserted_end = new.len().checked_sub(after.len())?;
        let same: usize = before.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
        let same = same.min(inserted_end).min(cursor);
        Some(Expansion {
            remove: before.get(same..)?.chars().count() as u32,
            insert: new.get(same..inserted_end)?.to_string(),
            back: new.get(cursor..inserted_end)?.chars().count() as u32,
        })
    }

    /// Las tablas de un esquema y sus relaciones, ya colocadas.
    pub fn diagram(&self, id: i64, schema: String) -> Result<diagram::Diagram> {
        let session = self.open_session(id)?;
        Ok(self.runtime.block_on(diagram::load(&session.meta, &schema))?)
    }

    pub fn cancel(&self, id: i64) -> Result<()> {
        let s = self.open_session(id)?;
        Ok(self.runtime.block_on(s.cancel())?)
    }

    pub fn commit(&self, id: i64) -> Result<()> {
        let s = self.open_session(id)?;
        Ok(self.runtime.block_on(s.commit())?)
    }

    pub fn rollback(&self, id: i64) -> Result<()> {
        let s = self.open_session(id)?;
        self.runtime.block_on(s.run("ROLLBACK", 0))?;
        Ok(())
    }

    /// Las sentencias de un texto, para ejecutar o revisar por separado.
    pub fn statements(&self, text: String) -> Vec<String> {
        sql::statements(&text).into_iter().map(str::to_string).collect()
    }

    pub fn history(&self, search: String) -> Result<Vec<HistoryEntry>> {
        Ok(lock(&self.store).history(&search, 500)?)
    }

    /// Las pestañas de consulta guardadas.
    pub fn tabs(&self) -> Result<Vec<SavedTab>> {
        Ok(lock(&self.store).tabs()?)
    }

    pub fn save_tabs(&self, tabs: Vec<SavedTab>) -> Result<()> {
        Ok(lock(&self.store).save_tabs(&tabs)?)
    }
}

impl Engine {
    fn profile(&self, id: i64) -> Result<Profile> {
        Ok(self.profiles()?.into_iter().find(|p| p.id == id).context(tr("La conexión ya no está registrada"))?)
    }

    fn session(&self, id: i64) -> Option<Session> {
        lock(&self.sessions).get(&id).cloned()
    }

    fn open_session(&self, id: i64) -> Result<Session> {
        Ok(self.session(id).context(tr("La conexión está cerrada"))?)
    }

    /// Sin nombres solo se pierde el autocompletado, así que no es un error.
    fn colors(&self) -> Result<BTreeMap<String, u32>> {
        let saved = lock(&self.store).setting("colors")?;
        Ok(saved.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    fn load_symbols(&self, id: i64) {
        let Some(session) = self.session(id) else { return };
        let loaded = self.runtime.block_on(async {
            // Conexión aparte: conserva el search_path de las consultas.
            let client = session.extra_connection().await?;
            symbols::load(&client, session.version).await
        });
        if let Ok(index) = loaded {
            lock(&self.symbols).insert(id, Arc::new(index));
        }
    }

    fn meta(&self, handle: u64) -> Result<Arc<Meta>> {
        Ok(lock(&self.metas).get(&handle).cloned().context(tr("Vuelva a ejecutar la consulta"))?)
    }

    fn change(&self, id: i64, handle: u64, row: Vec<Option<String>>, edit: Edit) -> Result<Vec<Option<String>>> {
        let session = self.open_session(id)?;
        let manual = self.profile(id)?.manual_commit;
        let meta = self.meta(handle)?;
        let source = meta.source.as_ref().context(tr("El resultado es de solo lectura"))?;
        let mut rows = vec![row];
        let statement = result::statement(source, &rows, &edit)?;
        let returned = self.runtime.block_on(async {
            if manual {
                session.run("BEGIN", 0).await?;
            }
            result::apply(&session, &statement).await
        })?;
        let mut row = rows.remove(0);
        if let Some(returned) = returned {
            result::merge(source, &mut row, returned);
        }
        Ok(row)
    }

    fn run(&self, id: i64, statement: String, record: bool) -> Result<Execution> {
        let session = self.open_session(id)?;
        let profile = self.profile(id)?;
        let max_rows = if profile.load_limit == 0 { usize::MAX } else { profile.load_limit as usize };
        let start = Instant::now();
        let outcome = self.runtime.block_on(async {
            if profile.manual_commit {
                session.run("BEGIN", 0).await?;
            }
            session.take_notices();
            let mut sets = session.run(&statement, max_rows).await?;
            // Tipos y tabla de origen, para alinear y editar en la rejilla.
            let parts = sql::statements(&statement);
            if parts.len() == sets.len() {
                for (set, part) in sets.iter_mut().zip(&parts).filter(|(s, _)| !s.columns.is_empty()) {
                    set.meta = result::describe(&session, part)
                        .await
                        .ok()
                        .filter(|m| m.kinds.len() == set.columns.len())
                        .map(Arc::new);
                }
            }
            anyhow::Ok(sets)
        });
        let millis = start.elapsed().as_millis() as i64;
        let mut lines = session.take_notices();
        let changes_objects = sql::statements(&statement).iter().any(|s| {
            let first = sql::tokens(s).into_iter().find(|t| !matches!(t.0, sql::Kind::Space | sql::Kind::Comment));
            first.is_some_and(|t| ["create", "alter", "drop"].iter().any(|k| t.1.eq_ignore_ascii_case(k)))
        });
        let mut entry = HistoryEntry {
            at: String::new(),
            connection: profile.name,
            database: profile.database,
            sql: statement,
            millis,
            rows: 0,
            error: None,
        };
        let mut results = Vec::new();
        match outcome {
            Ok(sets) => {
                entry.rows = sets.iter().map(|r| r.count).sum::<u64>() as i64;
                lines.push(fill(tr("Correcto: {} filas en {} ms"), &[&entry.rows, &millis]));
                results = sets.into_iter().map(|r| self.grid(r)).collect();
            }
            Err(e) => {
                entry.error = Some(format!("{e:#}"));
                lines.push(format!("{e:#}"));
            }
        }
        let failed = entry.error.is_some();
        if record {
            lock(&self.store).add_history(&entry)?;
        }
        if changes_objects && !failed {
            self.load_symbols(id);
        }
        Ok(Execution { results, messages: lines.join("\n"), failed })
    }

    fn grid(&self, set: crate::db::ResultSet) -> ResultGrid {
        let handle = self.next_handle.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut grid = ResultGrid {
            kinds: vec![ColumnKind::Text; set.columns.len()],
            columns: set.columns,
            rows: set.rows,
            count: set.count,
            editable: Vec::new(),
            read_only: String::new(),
            handle,
        };
        if let Some(meta) = set.meta {
            grid.kinds = meta
                .kinds
                .iter()
                .map(|k| match k {
                    result::Kind::Text => ColumnKind::Text,
                    result::Kind::Number => ColumnKind::Number,
                    result::Kind::Bool => ColumnKind::Bool,
                })
                .collect();
            grid.editable = meta.source.as_ref().map(|s| s.editable.clone()).unwrap_or_default();
            grid.read_only = meta.read_only.clone();
            lock(&self.metas).insert(handle, meta);
        }
        grid
    }
}

/// Colores del SQL, con posiciones UTF-16.
#[uniffi::export]
pub fn highlight_sql(text: String) -> Vec<Span> {
    spans(highlight::paint(&text))
}

/// El XML sangrado y sus colores; `None` si el valor no parece XML. Si está mal
/// formado se deja como está.
#[uniffi::export]
pub fn xml_view(text: String) -> Option<XmlView> {
    if !xml::looks_like(&text) {
        return None;
    }
    let text = xml::pretty(&text).unwrap_or(text);
    let spans = spans(xml::paint(&text));
    Some(XmlView { text, spans })
}

/// El nombre de un objeto como se muestra en el título de su ventana.
#[uniffi::export]
pub fn display_name(name: String) -> String {
    name.replace("character varying", "varchar")
}

/// Una versión más nueva, si la hay. Falla sin acceso a internet.
#[uniffi::export]
pub fn check_update() -> Result<Option<crate::update::Update>> {
    crate::update::clean_up();
    Ok(crate::update::check()?)
}

/// Descarga e instala; devuelve la aplicación que hay que volver a abrir.
#[uniffi::export]
pub fn install_update(update: crate::update::Update) -> Result<String> {
    Ok(crate::update::install(&update)?.display().to_string())
}

#[uniffi::export]
pub fn relaunch(target: String) {
    crate::update::relaunch(std::path::Path::new(&target));
}

/// Fija el idioma al arrancar; `choice` vacío es el del sistema.
#[uniffi::export]
pub fn use_language(choice: String, system: String) -> String {
    let code = crate::i18n::choose(&choice, &system);
    crate::i18n::set_language(code);
    code.into()
}

/// El texto en el idioma elegido.
#[uniffi::export]
pub fn translate(text: String) -> String {
    crate::i18n::lookup(&text).map_or(text, str::to_string)
}

#[uniffi::export]
pub fn revision() -> String {
    crate::REVISION.into()
}

/// Valida el XML; `xsd` es la ruta del esquema.
#[uniffi::export]
pub fn check_xml(text: String, xsd: Option<String>) -> xml::XmlCheck {
    xml::check(&text, xsd.as_deref().map(std::path::Path::new))
}

fn spans(parts: Vec<(Paint, &str)>) -> Vec<Span> {
    let mut start = 0;
    let mut spans = Vec::new();
    for (paint, part) in parts {
        let length = part.encode_utf16().count() as u32;
        let color = match paint {
            Paint::Plain => SqlColor::Plain,
            Paint::Keyword => SqlColor::Keyword,
            Paint::Type => SqlColor::Type,
            Paint::Function => SqlColor::Function,
            Paint::Operator => SqlColor::Operator,
            Paint::Str => SqlColor::Str,
            Paint::Number => SqlColor::Number,
            Paint::Comment => SqlColor::Comment,
        };
        if color != SqlColor::Plain {
            spans.push(Span { start, length, color });
        }
        start += length;
    }
    spans
}

fn section(title: &str, columns: &[&str], rows: Vec<Vec<String>>) -> DetailSection {
    DetailSection { title: title.into(), columns: columns.iter().map(|c| c.to_string()).collect(), rows }
}

fn sections(d: &catalog::Details) -> Vec<DetailSection> {
    let yes = |v: bool| if v { tr("Sí").to_string() } else { String::new() };
    let mut out = Vec::new();
    if !d.foreign_keys.is_empty() {
        let rows = d.foreign_keys.iter().map(|f| {
            vec![
                f.name.clone(),
                f.columns.join(", "),
                format!("{}.{}", f.ref_schema, f.ref_table),
                f.ref_columns.join(", "),
                f.on_update.clone(),
                f.on_delete.clone(),
                yes(f.deferrable),
                f.comment.clone().unwrap_or_default(),
            ]
        });
        let columns = [tr("Clave"), tr("Campos"), tr("Tabla"), tr("Campos referidos"), tr("Al actualizar"), tr("Al borrar"), tr("Diferible"), tr("Descripción")];
        out.push(section(tr("Claves foráneas"), &columns, rows.collect()));
    }
    let pairs = |list: &[(String, String)]| list.iter().map(|(a, b)| vec![a.clone(), b.clone()]).collect();
    if !d.constraints.is_empty() {
        out.push(section(tr("Restricciones"), &[tr("Nombre"), tr("Definición")], pairs(&d.constraints)));
    }
    if !d.indexes.is_empty() {
        let rows = d.indexes.iter().map(|i| {
            vec![
                i.name.clone(),
                i.expression.clone().unwrap_or_default(),
                i.columns.join(", "),
                i.method.clone(),
                yes(i.unique),
                yes(i.primary),
                i.predicate.clone().unwrap_or_default(),
                i.comment.clone().unwrap_or_default(),
            ]
        });
        let columns = [tr("Índice"), tr("Expresión"), tr("Campos"), tr("Tipo"), tr("Único"), tr("Clave primaria"), tr("Condición"), tr("Descripción")];
        out.push(section(tr("Índices"), &columns, rows.collect()));
    }
    if !d.triggers.is_empty() {
        out.push(section(tr("Disparadores"), &[tr("Nombre"), tr("Definición")], pairs(&d.triggers)));
    }
    let depends = [(tr("Depende de él"), &d.dependencies.used_by), (tr("Depende de"), &d.dependencies.uses)];
    let rows: Vec<Vec<String>> = depends
        .iter()
        .flat_map(|(side, list)| {
            list.iter().map(move |x| {
                let kind = x.object.kind.label().to_string();
                vec![side.to_string(), kind, format!("{}.{}", x.object.schema, x.object.name), x.via.join(", ")]
            })
        })
        .collect();
    if !rows.is_empty() {
        out.push(section(tr("Dependencias"), &[tr("Relación"), tr("Tipo"), tr("Objeto"), tr("Por")], rows));
    }
    out
}
