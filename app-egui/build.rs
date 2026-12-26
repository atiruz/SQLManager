//! En Windows mete en el ejecutable el icono, la versión y el autor.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=../assets/AppIcon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let numbers = version.replace('.', ",") + ",0";
    let icon = fs::canonicalize("../assets/AppIcon.ico").expect("icono");
    fs::copy(icon, out.join("app.ico")).expect("copiar el icono");
    let script = format!(
        r#"1 ICON "app.ico"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040A04B0"
    BEGIN
      VALUE "CompanyName", "Victor Rommel Zurita"
      VALUE "FileDescription", "SQLManager"
      VALUE "ProductName", "SQLManager"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x040A, 1200
  END
END
"#
    );
    fs::write(out.join("app.rc"), script).expect("escribir app.rc");
    // `zig rc` viene con el compilador que se usa para cruzar desde macOS;
    // sin él, el ejecutable sale igual, solo que sin estos datos.
    let done = Command::new("zig").current_dir(&out).args(["rc", "/fo", "app.res", "app.rc"]).status();
    if done.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-link-arg-bins={}", out.join("app.res").display());
    } else {
        println!("cargo:warning=No se pudo compilar el recurso de Windows (falta zig)");
    }
}
