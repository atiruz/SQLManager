//! Túneles: SSH con el cliente OpenSSH del sistema, o a través de un proxy
//! HTTP con el método `CONNECT`.
use crate::i18n::{fill, tr};
use super::store::Profile;
use anyhow::{bail, Context, Result};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};

/// Variable con la que ssh pide la contraseña a este mismo programa.
const ASKPASS_SECRET: &str = "PGMRT_SSH_SECRET";

/// Si ssh invocó el programa como `SSH_ASKPASS`, responde y devuelve `true`.
pub fn answer_askpass() -> bool {
    let Ok(secret) = std::env::var(ASKPASS_SECRET) else { return false };
    let prompt = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    // Nunca se entrega el secreto ante otras preguntas (p. ej. confirmar una clave).
    if prompt.contains("password") || prompt.contains("passphrase") {
        println!("{secret}");
    } else {
        std::process::exit(1);
    }
    true
}

/// El proceso ssh, o el puente por el proxy, termina al soltar el último
/// propietario.
pub struct Tunnel {
    pub local_port: u16,
    _child: Option<Child>,
    bridge: Option<tokio::task::AbortHandle>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        if let Some(bridge) = &self.bridge {
            bridge.abort();
        }
    }
}

fn checked<'a>(label: &str, value: &'a str) -> Result<&'a str> {
    let v = value.trim();
    // Un valor que empiece por '-' se interpretaría como opción de ssh.
    if v.starts_with('-') || v.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("{}", fill(tr("{} no válido: {}"), &[&label, &v]));
    }
    Ok(v)
}

fn arguments(p: &Profile, local_port: u16, has_secret: bool) -> Result<Vec<String>> {
    let server = checked(tr("Servidor SSH"), &p.ssh_host)?;
    if server.is_empty() {
        bail!(tr("Indique el servidor SSH"));
    }
    let target = checked(tr("Servidor de base de datos"), &p.host)?;
    let target = if target.contains(':') { format!("[{target}]") } else { target.to_string() };
    let mut args: Vec<String> = ["-N", "-T"].map(String::from).to_vec();
    let mut option = |o: &str| args.extend(["-o".to_string(), o.to_string()]);
    option("ExitOnForwardFailure=yes");
    option("ConnectTimeout=10");
    option("ServerAliveInterval=30");
    option("ControlMaster=no");
    option("ControlPath=none");
    // Una clave de servidor que cambió se rechaza en ambos modos.
    option(if p.ssh_accept_new { "StrictHostKeyChecking=accept-new" } else { "StrictHostKeyChecking=yes" });
    if !has_secret {
        option("BatchMode=yes");
    }
    if let Ok(file) = std::env::var("PGMRT_KNOWN_HOSTS") {
        option(&format!("UserKnownHostsFile={file}"));
    }
    args.extend(["-L".into(), format!("127.0.0.1:{local_port}:{target}:{}", p.port)]);
    args.extend(["-p".into(), p.ssh_port.to_string()]);
    let user = checked(tr("Usuario SSH"), &p.ssh_user)?;
    if !user.is_empty() {
        args.extend(["-l".into(), user.into()]);
    }
    if p.ssh_use_key {
        let key = p.ssh_key.trim();
        if key.is_empty() {
            bail!(tr("Indique el archivo de clave privada"));
        }
        if key.to_ascii_lowercase().ends_with(".ppk") {
            bail!(tr("OpenSSH no lee claves .ppk. Conviértala con: puttygen clave.ppk -O private-openssh -o clave"));
        }
        args.extend(["-i".into(), key.into()]);
    } else if has_secret {
        // Con contraseña, las claves del agente agotarían los intentos.
        args.extend(["-o".into(), "PreferredAuthentications=password,keyboard-interactive".into()]);
    }
    args.extend(["--".into(), server.into()]);
    Ok(args)
}

/// `secret` es la contraseña SSH o la frase de la clave; vacío usa claves o agente.
pub async fn open(p: &Profile, secret: &str) -> Result<Arc<Tunnel>> {
    if p.http_tunnel {
        return open_proxy(p, secret).await;
    }
    let local_port = std::net::TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
    let mut cmd = Command::new("ssh");
    cmd.args(arguments(p, local_port, !secret.is_empty())?)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if !secret.is_empty() {
        let askpass = match std::env::var_os("PGMRT_ASKPASS_PROGRAM") {
            Some(path) => path.into(),
            None => std::env::current_exe()?,
        };
        cmd.env("SSH_ASKPASS", askpass).env("SSH_ASKPASS_REQUIRE", "force").env(ASKPASS_SECRET, secret);
    }
    let mut child = cmd.spawn().context(tr("No se pudo ejecutar ssh (instale el cliente OpenSSH)"))?;

    // Se vacía stderr continuamente y se conserva el final para los errores.
    let log = Arc::new(Mutex::new(Vec::<u8>::new()));
    let mut stderr = child.stderr.take().context(tr("Sin salida de ssh"))?;
    let sink = log.clone();
    let reader = tokio::spawn(async move {
        let mut chunk = [0u8; 1024];
        while let Ok(n @ 1..) = stderr.read(&mut chunk).await {
            let mut log = sink.lock().unwrap_or_else(|e| e.into_inner());
            log.extend_from_slice(&chunk[..n]);
            let excess = log.len().saturating_sub(4096);
            log.drain(..excess);
        }
    });

    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            let _ = tokio::time::timeout(Duration::from_secs(1), reader).await;
            let log = log.lock().unwrap_or_else(|e| e.into_inner());
            let mut message = fill(tr("El túnel SSH falló: {}"), &[&String::from_utf8_lossy(&log).trim()]);
            if message.contains("Host key verification failed") {
                message += tr("\nConéctese una vez con ssh desde la terminal para comprobar la clave, \
                            o marque «Aceptar la clave de un servidor nuevo».");
            }
            bail!(message);
        }
        if tokio::net::TcpStream::connect(("127.0.0.1", local_port)).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if child.try_wait()?.is_none() {
                return Ok(Arc::new(Tunnel { local_port, _child: Some(child), bridge: None }));
            }
            continue;
        }
        if start.elapsed() > Duration::from_secs(20) {
            bail!(tr("El túnel SSH no respondió a tiempo"));
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// Pide al proxy una conexión hasta `target` («servidor:puerto»).
async fn through_proxy(proxy: (String, u16), target: String, authorization: Option<String>) -> Result<TcpStream> {
    let task = async {
        let mut stream = TcpStream::connect((proxy.0.as_str(), proxy.1))
            .await
            .with_context(|| fill(tr("No se pudo conectar con el proxy {}:{}"), &[&proxy.0, &proxy.1]))?;
        let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
        if let Some(credentials) = authorization {
            request += &format!("Proxy-Authorization: Basic {credentials}\r\n");
        }
        request += "\r\n";
        stream.write_all(request.as_bytes()).await?;
        // Byte a byte, para no consumir lo que ya sea de PostgreSQL.
        let mut reply = Vec::new();
        while !reply.ends_with(b"\r\n\r\n") {
            if reply.len() > 8192 {
                bail!(tr("Respuesta demasiado larga del proxy"));
            }
            reply.push(stream.read_u8().await.context(tr("El proxy cerró la conexión"))?);
        }
        let reply = String::from_utf8_lossy(&reply);
        let status = reply.lines().next().unwrap_or_default();
        match status.split_whitespace().nth(1) {
            Some("200") => Ok(stream),
            Some("407") => bail!(tr("El proxy rechazó el usuario o la contraseña")),
            _ => bail!("{}", fill(tr("El proxy no abrió la conexión: {}"), &[&status])),
        }
    };
    tokio::time::timeout(Duration::from_secs(15), task).await.context(tr("El proxy no respondió a tiempo"))?
}

async fn open_proxy(p: &Profile, secret: &str) -> Result<Arc<Tunnel>> {
    let host = checked(tr("Servidor proxy"), &p.ssh_host)?.to_string();
    if host.is_empty() {
        bail!(tr("Indique el servidor proxy"));
    }
    let target = checked(tr("Servidor de base de datos"), &p.host)?;
    let target = if target.contains(':') { format!("[{target}]:{}", p.port) } else { format!("{target}:{}", p.port) };
    let user = p.ssh_user.trim();
    let authorization = (!user.is_empty()).then(|| base64(format!("{user}:{secret}").as_bytes()));
    let proxy = (host, p.ssh_port);
    // Se prueba antes, para informar aquí de un proxy o una contraseña mal puestos.
    drop(through_proxy(proxy.clone(), target.clone(), authorization.clone()).await?);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let local_port = listener.local_addr()?.port();
    let bridge = tokio::spawn(async move {
        while let Ok((mut local, _)) = listener.accept().await {
            let (proxy, target, authorization) = (proxy.clone(), target.clone(), authorization.clone());
            tokio::spawn(async move {
                // Si falla, al cerrar `local` PostgreSQL informa del corte.
                if let Ok(mut remote) = through_proxy(proxy, target, authorization).await {
                    let _ = tokio::io::copy_bidirectional(&mut local, &mut remote).await;
                }
            });
        }
    });
    Ok(Arc::new(Tunnel { local_port, _child: None, bridge: Some(bridge.abort_handle()) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_proxy_credentials() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("ana:clave", "YW5hOmNsYXZl")] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }

    #[test]
    fn rejects_option_injection_and_checks_host_keys_by_default() {
        let mut p = Profile { ssh_host: "-oProxyCommand=x".into(), ..Default::default() };
        assert!(arguments(&p, 1, false).is_err());
        p.ssh_host = "bastion".into();
        p.ssh_user = "-x".into();
        assert!(arguments(&p, 1, false).is_err());
        p.ssh_user = "ana".into();
        p.host = "::1".into();
        let a = arguments(&p, 6000, false).unwrap().join(" ");
        assert!(a.contains("StrictHostKeyChecking=yes") && a.contains("BatchMode=yes"), "{a}");
        assert!(a.contains("127.0.0.1:6000:[::1]:5432") && a.ends_with("-- bastion"), "{a}");
        p.ssh_key = "/k".into();
        assert!(!arguments(&p, 1, false).unwrap().contains(&"-i".to_string()));
        p.ssh_use_key = true;
        assert!(arguments(&p, 1, false).unwrap().contains(&"-i".to_string()));
        p.ssh_key = "C:\\llaves\\dsa.PPK".into();
        assert!(arguments(&p, 1, false).is_err());
    }
}
