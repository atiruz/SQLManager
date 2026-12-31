#!/bin/sh
# Compila SQLManager para Linux (x86_64) dentro de Docker y lo deja en
# dist/linux/. Necesita Docker en marcha (por ejemplo, `colima start`).
set -e
cd "$(dirname "$0")"
VERSION=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\).*/\1/p' app-egui/Cargo.toml)
NAME="SQLManager-$VERSION-linux-x86_64"
OUT="dist/linux/$NAME"
rm -rf "$OUT" "dist/linux/$NAME.tar.gz"
mkdir -p "$OUT"
# Los volúmenes guardan lo descargado y compilado para la próxima vez.
docker run --rm --platform linux/amd64 -e SQLMANAGER_REV="$(date +%y%m%d)" \
    -v "$PWD:/src:ro" -v "$PWD/$OUT:/out" \
    -v sqlmanager-cargo:/usr/local/cargo/registry -v sqlmanager-target:/target \
    rust:1.93-bookworm sh -ec '
        apt-get update -qq
        apt-get install -y -qq --no-install-recommends libdbus-1-dev libssl-dev pkg-config >/dev/null
        mkdir /build && cd /src && tar --exclude=./target --exclude=./dist -cf - . | tar -xf - -C /build
        cd /build
        # Emulando x86_64 (Mac con Apple Silicon) el enlazador a veces se cae
        # sin motivo: lo ya compilado se conserva y se vuelve a intentar.
        for i in 1 2 3 4; do
            CARGO_TARGET_DIR=/target cargo build -j 2 --release --locked -p pg_manager_rt && break
            [ $i = 4 ] && exit 1
        done
        cp /target/release/SQLManager /out/
    '
cp assets/icon.png "$OUT/sqlmanager.png"
cat > "$OUT/instalar.sh" <<'SH'
#!/bin/sh
# Instala SQLManager para el usuario actual y lo añade al menú de aplicaciones.
set -e
cd "$(dirname "$0")"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$HOME/.local/bin" "$DATA/applications" "$DATA/icons"
install -m 755 SQLManager "$HOME/.local/bin/SQLManager"
cp sqlmanager.png "$DATA/icons/sqlmanager.png"
cat > "$DATA/applications/sqlmanager.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=SQLManager
Comment=Administrador de PostgreSQL, por Victor Rommel Zurita
Exec="$HOME/.local/bin/SQLManager"
Icon=$DATA/icons/sqlmanager.png
Categories=Development;Database;
Terminal=false
DESKTOP
echo "SQLManager instalado. Búsquelo en el menú de aplicaciones."
SH
chmod +x "$OUT/instalar.sh"
cat > "$OUT/LEEME.txt" <<TXT
SQLManager $VERSION para Linux (64 bits, x86_64)
Aplicacion hecha por Victor Rommel Zurita.

Abrir sin instalar:  ./SQLManager
Instalar en el menu: ./instalar.sh

Compilado en Debian 12: necesita glibc 2.36 o posterior (Debian 12,
Ubuntu 23.04, Fedora 37 o mas nuevos), OpenSSL 3 y libdbus.
Las contrasenas se guardan en GNOME Keyring o KWallet, que debe estar activo.
Para respaldos hace falta pg_dump/pg_restore y para tuneles SSH, ssh.
TXT
# Sin los metadatos de macOS, que en Linux solo estorban.
COPYFILE_DISABLE=1 tar --no-xattrs -czf "dist/linux/$NAME.tar.gz" -C dist/linux "$NAME"
echo "Listo: dist/linux/$NAME.tar.gz"
