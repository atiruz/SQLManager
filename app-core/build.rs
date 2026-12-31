//! La revisión es la fecha de compilación (AAMMDD). `SQLMANAGER_REV` permite
//! fijarla, para compilar en un contenedor con la fecha del equipo.
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// La fecha local; Windows no tiene `date +%y%m%d`, así que allí es la UTC.
fn today() -> String {
    let local = Command::new("date").arg("+%y%m%d").output().ok().filter(|o| o.status.success());
    if let Some(text) = local.and_then(|o| String::from_utf8(o.stdout).ok()) {
        if text.trim().len() == 6 {
            return text.trim().to_string();
        }
    }
    let days = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    // Días desde 1970 a año, mes y día (algoritmo de Howard Hinnant).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{:02}{month:02}{day:02}", year % 100)
}

fn main() {
    let fixed = std::env::var("SQLMANAGER_REV").ok().filter(|v| !v.is_empty());
    println!("cargo:rustc-env=SQLMANAGER_REV={}", fixed.unwrap_or_else(today));
    println!("cargo:rerun-if-env-changed=SQLMANAGER_REV");
    // Un archivo que no existe: así se vuelve a mirar la fecha en cada compilación.
    println!("cargo:rerun-if-changed=siempre");
}
