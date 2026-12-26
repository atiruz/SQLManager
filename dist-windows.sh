#!/bin/sh
# Compila SQLManager para Windows (64 bits) desde macOS y lo deja en
# dist/windows/. Necesita zig, cargo-zigbuild y el objetivo de Rust
# x86_64-pc-windows-gnu.
set -e
cd "$(dirname "$0")"
VERSION=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\).*/\1/p' app-egui/Cargo.toml)
NAME="SQLManager-$VERSION-windows-x64"
cargo zigbuild --release -p pg_manager_rt --target x86_64-pc-windows-gnu
rm -rf "dist/windows/$NAME" "dist/windows/$NAME.zip"
mkdir -p "dist/windows/$NAME"
cp target/x86_64-pc-windows-gnu/release/SQLManager.exe "dist/windows/$NAME/"
printf '%s\r\n' \
    "SQLManager $VERSION para Windows (64 bits)" \
    "Aplicacion hecha por Victor Rommel Zurita." \
    "" \
    "No se instala: descomprima y abra SQLManager.exe." \
    "Al no estar firmada, Windows puede avisar la primera vez." \
    "Para respaldos hace falta pg_dump/pg_restore (instalador de PostgreSQL)" \
    "y para tuneles SSH, el cliente OpenSSH de Windows." \
    > "dist/windows/$NAME/LEEME.txt"
(cd dist/windows && zip -qr -X "$NAME.zip" "$NAME")
echo "Listo: dist/windows/$NAME.zip"
