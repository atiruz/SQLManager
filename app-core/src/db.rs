//! Conexión y ejecución de SQL.
use crate::i18n::{tr};
use super::{store::Profile, tunnel::{self, Tunnel}};
use anyhow::{anyhow, bail, Result};
use futures_util::{future::poll_fn, pin_mut, TryStreamExt};
use native_tls::TlsConnector;
use postgres_native_tls::MakeTlsConnector;
use std::sync::{Arc, Mutex};
use tokio_postgres::{config::SslMode, AsyncMessage, CancelToken, Client, Config, SimpleQueryMessage};

/// Avisos (NOTICE, WARNING…) que envía el servidor por una conexión.
pub type Notices = Arc<Mutex<Vec<String>>>;

pub const MIN_VERSION: i32 = 100_000;

fn tls(ssl_mode: &str) -> Result<MakeTlsConnector> {
    let mut b = TlsConnector::builder();
    // Igual que libpq: solo verify-full valida el certificado y el nombre.
    if ssl_mode != "verify-full" {
        b.danger_accept_invalid_certs(true);
        b.danger_accept_invalid_hostnames(true);
    }
    Ok(MakeTlsConnector::new(b.build()?))
}

async fn connect_one(p: &Profile, password: &str, via: Option<&Tunnel>) -> Result<(Client, Notices)> {
    let mut c = Config::new();
    c.host(&p.host)
        .port(via.map_or(p.port, |t| t.local_port))
        .dbname(&p.database)
        .user(&p.user)
        .application_name("SQLManager")
        .connect_timeout(std::time::Duration::from_secs(10))
        .ssl_mode(match p.ssl_mode.as_str() {
            "disable" => SslMode::Disable,
            "require" | "verify-full" => SslMode::Require,
            _ => SslMode::Prefer,
        });
    if via.is_some() {
        // Se conecta al extremo local, pero el certificado se valida contra `host`.
        c.hostaddr(std::net::Ipv4Addr::LOCALHOST.into());
    }
    if !password.is_empty() {
        c.password(password);
    }
    let (client, mut connection) = c.connect(tls(&p.ssl_mode)?).await.map_err(describe)?;
    let notices = Notices::default();
    let inbox = notices.clone();
    tokio::spawn(async move {
        // Si la conexión cae, la siguiente consulta devolverá el error.
        while let Some(Ok(message)) = poll_fn(|cx| connection.poll_message(cx)).await {
            let AsyncMessage::Notice(n) = message else { continue };
            let mut line = format!("{}: {}", n.severity(), n.message());
            for (label, v) in [(tr("Detalle"), n.detail()), (tr("Sugerencia"), n.hint())] {
                if let Some(v) = v {
                    line += &format!("\n{label}: {v}");
                }
            }
            if let Ok(mut list) = inbox.lock() {
                // Un bucle con RAISE no debe agotar la memoria.
                if list.len() < 1000 {
                    list.push(line);
                }
            }
        }
    });
    Ok((client, notices))
}

/// Mensaje de error con el detalle que envía el servidor.
pub fn describe(e: tokio_postgres::Error) -> anyhow::Error {
    let Some(db) = e.as_db_error() else {
        return match std::error::Error::source(&e) {
            Some(cause) => anyhow!("{e}: {cause}"),
            None => anyhow!("{e}"),
        };
    };
    let mut m = format!("{}: {}", db.severity(), db.message());
    for (label, v) in [(tr("Detalle"), db.detail()), (tr("Sugerencia"), db.hint()), (tr("Contexto"), db.where_())] {
        if let Some(v) = v {
            m += &format!("\n{label}: {v}");
        }
    }
    m += &format!("\nSQLSTATE {}", db.code().code());
    anyhow!(m)
}

#[derive(Debug, Default, Clone)]
pub struct ResultSet {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    /// Filas que devolvió o afectó la sentencia (puede superar `rows.len()`).
    pub count: u64,
    /// Tipos y tabla de origen, cuando se han averiguado.
    pub meta: Option<Arc<super::result::Meta>>,
}

impl ResultSet {
    pub fn truncated(&self) -> bool {
        !self.columns.is_empty() && self.count > self.rows.len() as u64
    }
}

/// Dos conexiones: la del editor conserva las transacciones del usuario y la
/// de metadatos evita que el árbol de objetos interfiera con ellas.
#[derive(Clone)]
pub struct Session {
    pub editor: Arc<Client>,
    /// Avisos pendientes de la conexión del editor.
    notices: Notices,
    pub meta: Arc<Client>,
    pub profile: Profile,
    pub password: String,
    pub version: i32,
    /// Vive mientras viva alguna copia de la sesión.
    pub tunnel: Option<Arc<Tunnel>>,
    /// El plan o análisis en curso, que usa una conexión aparte.
    pub analysis: Running,
}

/// Lo necesario para cancelar lo que corre en una conexión aparte.
pub type Running = Arc<Mutex<Option<CancelToken>>>;

impl Session {
    /// Confirma la transacción abierta. Si una sentencia falló, PostgreSQL
    /// convertiría el COMMIT en ROLLBACK sin avisar, así que antes se comprueba.
    pub async fn commit(&self) -> anyhow::Result<()> {
        if self.run("SELECT 1", 0).await.is_err() {
            anyhow::bail!(tr("La transacción tiene un error y no se puede confirmar. Pulse Revertir."));
        }
        self.run("COMMIT", 0).await?;
        Ok(())
    }

    pub async fn open(profile: Profile, password: String, ssh_secret: String) -> Result<Self> {
        let tunnel = match profile.ssh_enabled {
            true => Some(tunnel::open(&profile, &ssh_secret).await?),
            false => None,
        };
        let (meta, _) = connect_one(&profile, &password, tunnel.as_deref()).await?;
        let version: i32 = meta
            .query_one("SELECT current_setting('server_version_num')::int4", &[])
            .await
            .map_err(describe)?
            .get(0);
        if version < MIN_VERSION {
            bail!(tr("SQLManager requiere PostgreSQL 10 o posterior"));
        }
        let (editor, notices) = connect_one(&profile, &password, tunnel.as_deref()).await?;
        let analysis = Running::default();
        Ok(Self { editor: Arc::new(editor), notices, meta: Arc::new(meta), profile, password, version, tunnel, analysis })
    }

    pub fn version_text(&self) -> String {
        format!("{}.{}", self.version / 10000, self.version % 10000)
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.editor.cancel_token()
    }

    /// Detiene la consulta del editor y, si lo hay, el plan o análisis.
    pub async fn cancel(&self) -> Result<()> {
        self.cancel_analysis().await?;
        self.cancel_token().cancel_query(tls(&self.profile.ssl_mode)?).await.map_err(describe)
    }

    pub async fn cancel_analysis(&self) -> Result<()> {
        let token = self.analysis.lock().ok().and_then(|t| t.clone());
        match token {
            Some(token) => token.cancel_query(tls(&self.profile.ssl_mode)?).await.map_err(describe),
            None => Ok(()),
        }
    }

    /// Conexión aparte, para operaciones que no deben tocar la del editor.
    pub async fn extra_connection(&self) -> Result<Client> {
        Ok(connect_one(&self.profile, &self.password, self.tunnel.as_deref()).await?.0)
    }

    /// La misma sesión con una conexión de editor propia.
    pub async fn with_own_editor(self) -> Result<Self> {
        let (editor, notices) = connect_one(&self.profile, &self.password, self.tunnel.as_deref()).await?;
        Ok(Self { editor: Arc::new(editor), notices, analysis: Running::default(), ..self })
    }

    /// Entrega y olvida los avisos recibidos.
    pub fn take_notices(&self) -> Vec<String> {
        self.notices.lock().map(|mut list| std::mem::take(&mut *list)).unwrap_or_default()
    }

    pub async fn run(&self, sql: &str, max_rows: usize) -> Result<Vec<ResultSet>> {
        run(&self.editor, sql, max_rows).await
    }
}

/// Ejecuta una o varias sentencias; todos los valores llegan como texto.
pub async fn run(client: &Client, sql: &str, max_rows: usize) -> Result<Vec<ResultSet>> {
    let stream = client.simple_query_raw(sql).await.map_err(describe)?;
    pin_mut!(stream);
    let (mut out, mut current) = (Vec::new(), ResultSet::default());
    while let Some(message) = stream.try_next().await.map_err(describe)? {
        match message {
            SimpleQueryMessage::RowDescription(cols) => {
                current.columns = cols.iter().map(|c| c.name().to_string()).collect();
            }
            SimpleQueryMessage::Row(row) => {
                if current.rows.len() < max_rows {
                    current.rows.push((0..row.len()).map(|i| row.get(i).map(str::to_string)).collect());
                }
            }
            SimpleQueryMessage::CommandComplete(n) => {
                current.count = n;
                out.push(std::mem::take(&mut current));
            }
            _ => {}
        }
    }
    Ok(out)
}
