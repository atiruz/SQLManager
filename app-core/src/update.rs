//! Actualizaciones: consulta la última versión publicada en GitHub y, si el
//! usuario quiere, la descarga, comprueba su huella y reemplaza la instalada.
use crate::i18n::{fill, tr};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/atiruz/SQLManager/releases/latest";
/// Solo se descarga de las publicaciones de este repositorio.
const DOWNLOADS: &str = "https://github.com/atiruz/SQLManager/releases/download/";
const PAGE: &str = "https://github.com/atiruz/SQLManager/releases/latest";
const MAX_SIZE: u64 = 500 * 1024 * 1024;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// Una versión más nueva que la instalada.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Update {
    pub version: String,
    /// Dónde verla y descargarla a mano.
    pub page: String,
    pub url: String,
    pub size: u64,
    /// Huella que publica GitHub.
    pub sha256: String,
}

/// El final del nombre del instalador de este equipo.
fn suffix() -> &'static str {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") { "-macos-arm64.dmg" } else { "-macos-x86_64.dmg" }
    } else if cfg!(windows) {
        "-windows-x64.exe"
    } else {
        "-linux-x86_64"
    }
}

/// `v1.10` es posterior a `1.9.3`.
fn newer(candidate: &str, current: &str) -> bool {
    let parts = |text: &str| -> Option<[u64; 3]> {
        let mut out = [0; 3];
        for (i, part) in text.trim().trim_start_matches('v').split('.').enumerate() {
            *out.get_mut(i)? = part.parse().ok()?;
        }
        Some(out)
    };
    matches!((parts(candidate), parts(current)), (Some(a), Some(b)) if a > b)
}

/// La respuesta de GitHub, si trae algo posterior a `current` para este equipo.
fn read(json: &str, current: &str) -> Result<Option<Update>> {
    let release: serde_json::Value = serde_json::from_str(json)?;
    let tag = release["tag_name"].as_str().context(tr("GitHub no indicó la versión"))?;
    if !newer(tag, current) {
        return Ok(None);
    }
    let asset = release["assets"]
        .as_array()
        .and_then(|list| list.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(suffix()))));
    // Una publicación a medias (sin el instalador de este equipo) no se avisa.
    let Some(asset) = asset else { return Ok(None) };
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    Ok(Some(Update {
        version: tag.trim_start_matches('v').to_string(),
        page: PAGE.into(),
        url: text(&asset["browser_download_url"]),
        size: asset["size"].as_u64().unwrap_or_default(),
        sha256: text(&asset["digest"]).strip_prefix("sha256:").unwrap_or_default().to_string(),
    }))
}

fn agent() -> Result<ureq::Agent> {
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(native_tls::TlsConnector::new()?))
        .https_only(true)
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(30))
        .user_agent("SQLManager")
        .build())
}

/// `None` si ya se tiene la última. Falla sin acceso a internet.
pub fn check() -> Result<Option<Update>> {
    let answer = agent()?.get(LATEST).set("Accept", "application/vnd.github+json").call();
    let text = answer.context(tr("No se pudo consultar la última versión"))?.into_string()?;
    read(&text, CURRENT)
}

/// Descarga a `file` y comprueba el tamaño y la huella.
fn download(update: &Update, file: &Path) -> Result<()> {
    if !update.url.starts_with(DOWNLOADS) || update.url.contains("..") {
        bail!("{}", tr("La descarga no viene de las publicaciones de SQLManager"));
    }
    if update.sha256.len() != 64 || update.size == 0 || update.size > MAX_SIZE {
        bail!("{}", tr("La publicación no trae los datos para comprobar la descarga"));
    }
    let answer = agent()?.get(&update.url).call().context(tr("No se pudo descargar"))?;
    let mut input = answer.into_reader().take(update.size + 1);
    let mut output = std::fs::File::create(file)?;
    let (mut hash, mut total, mut buffer) = (Sha256::new(), 0_u64, vec![0; 64 * 1024]);
    loop {
        let read = input.read(&mut buffer).context(tr("No se pudo descargar"))?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        total += read as u64;
    }
    output.sync_all()?;
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if total != update.size || !found.eq_ignore_ascii_case(&update.sha256) {
        bail!("{}", tr("La descarga llegó incompleta o alterada; no se cambió nada"));
    }
    Ok(())
}

/// La carpeta `.app` que contiene a `exe`.
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.parent()?.parent()?.parent()?;
    bundle.extension().is_some_and(|e| e == "app").then(|| bundle.to_path_buf())
}

fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<()> {
    let out = std::process::Command::new(program).args(args).output()?;
    if !out.status.success() {
        bail!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// Cambia la aplicación de macOS por la que viene en la imagen de disco.
fn replace_bundle(image: &Path, bundle: &Path, work: &Path) -> Result<()> {
    let folder = bundle.parent().context(tr("No se encontró la aplicación instalada"))?;
    let (new, old) = (folder.join(".SQLManager-nueva.app"), folder.join(".SQLManager-anterior.app"));
    let _ = std::fs::remove_dir_all(&new);
    let _ = std::fs::remove_dir_all(&old);
    let mount = work.join("imagen");
    std::fs::create_dir_all(&mount)?;
    let attach: [&std::ffi::OsStr; 6] =
        ["attach".as_ref(), "-nobrowse".as_ref(), "-readonly".as_ref(), "-mountpoint".as_ref(), mount.as_ref(), image.as_ref()];
    run("/usr/bin/hdiutil", &attach)?;
    let source = mount.join("SQLManager.app");
    let copied = run("/usr/bin/ditto", &[source.as_ref(), new.as_ref()])
        .and_then(|_| run("/usr/bin/codesign", &["--verify".as_ref(), "--deep".as_ref(), new.as_ref()]));
    let detached = run("/usr/bin/hdiutil", &["detach".as_ref(), mount.as_ref()]);
    if let Err(e) = copied {
        let _ = std::fs::remove_dir_all(&new);
        return Err(e);
    }
    detached?;
    std::fs::rename(bundle, &old)?;
    if let Err(e) = std::fs::rename(&new, bundle) {
        std::fs::rename(&old, bundle)?;
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// Dónde queda apartado el ejecutable anterior en Windows, que no deja borrar
/// el que está en marcha.
fn previous(exe: &Path) -> PathBuf {
    exe.with_extension("anterior")
}

/// Cambia el ejecutable por el descargado, que está en su misma carpeta.
fn replace_executable(new: &Path, exe: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(new, exe)?;
    }
    #[cfg(not(unix))]
    {
        let old = previous(exe);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old)?;
        if let Err(e) = std::fs::rename(new, exe) {
            std::fs::rename(&old, exe)?;
            return Err(e.into());
        }
    }
    Ok(())
}

/// Instala sobre la aplicación a la que pertenece `exe`; devuelve lo que hay
/// que abrir para usar la versión nueva.
fn install_over(update: &Update, exe: &Path) -> Result<PathBuf> {
    if cfg!(target_os = "macos") {
        // La variante que no va en una `.app`, o abierta desde la imagen de disco.
        let bundle = bundle_of(exe).context(tr("Esta copia no se puede reemplazar sola: descargue la versión nueva"))?;
        let work = std::env::temp_dir().join(format!("sqlmanager-{}", std::process::id()));
        std::fs::create_dir_all(&work)?;
        let image = work.join("SQLManager.dmg");
        let done = download(update, &image).and_then(|_| replace_bundle(&image, &bundle, &work));
        let _ = std::fs::remove_file(&image);
        let _ = std::fs::remove_dir(work.join("imagen"));
        let _ = std::fs::remove_dir(&work);
        done.map(|_| bundle)
    } else {
        let new = exe.with_extension("nueva");
        let done = download(update, &new).and_then(|_| replace_executable(&new, exe));
        let _ = std::fs::remove_file(&new);
        done.map(|_| exe.to_path_buf())
    }
}

pub fn install(update: &Update) -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    install_over(update, &exe).with_context(|| fill(tr("No se pudo instalar la versión {}"), &[&update.version]))
}

/// Borra lo que dejó una actualización anterior.
pub fn clean_up() {
    if cfg!(windows) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::remove_file(previous(&exe));
        }
    }
}

/// Abre la versión instalada una vez que esta se haya cerrado.
pub fn relaunch(target: &Path) {
    let spawned = if cfg!(target_os = "macos") {
        let script = "sleep 1; /usr/bin/open -n \"$0\"";
        std::process::Command::new("/bin/sh").arg("-c").arg(script).arg(target).spawn()
    } else {
        std::process::Command::new(target).spawn()
    };
    // Si no se pudo, la versión nueva se abre la próxima vez.
    drop(spawned);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(newer("v1.2", "1.1.0") && newer("v1.10", "1.9.3") && newer("2.0", "1.9"));
        assert!(!newer("v1.1", "1.1.0") && !newer("v1.0", "1.1.0") && !newer("beta", "1.0"));
    }

    #[test]
    fn offers_only_a_newer_release_with_an_installer_for_this_system() {
        let json = format!(
            r#"{{"tag_name":"v1.2","assets":[{{"name":"SQLManager-1.2{}","size":10,"digest":"sha256:ab",
                "browser_download_url":"{DOWNLOADS}v1.2/x"}}]}}"#,
            suffix()
        );
        let found = read(&json, "1.1.0").unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.sha256.as_str(), found.size), ("1.2", "ab", 10));
        assert_eq!(read(&json, "1.2.0").unwrap(), None);
        assert_eq!(read(r#"{"tag_name":"v9","assets":[]}"#, "1.1.0").unwrap(), None);
    }

    #[test]
    fn refuses_downloads_from_elsewhere() {
        let update = Update { version: "9".into(), page: PAGE.into(), url: "https://example.com/x".into(), size: 1, sha256: "a".repeat(64) };
        assert!(download(&update, Path::new("/no-se-escribe")).is_err());
    }
}
