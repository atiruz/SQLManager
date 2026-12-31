#!/bin/sh
# Compila SQLManager y lo deja como aplicación en dist/.
# Mientras no se vuelva a ejecutar, el programa no cambia y macOS recuerda el
# permiso del llavero («Permitir siempre»).
set -e
cd "$(dirname "$0")"
cargo build --release -p pg_manager_rt
APP=dist/SQLManager-egui.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp assets/AppIcon.icns "$APP/Contents/Resources/"
cp target/release/SQLManager "$APP/Contents/MacOS/"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SQLManager</string>
<key>CFBundleIdentifier</key><string>local.pgmanagerrt</string>
<key>CFBundleName</key><string>SQLManager</string>
<key>CFBundleShortVersionString</key><string>1.1</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# Firma con el certificado local, si existe.
CERT="Victor Rommel Zurita"
ID=$(security find-identity -p codesigning | awk -v n="\"$CERT\"" 'index($0, n) { print $2; exit }')
if [ -n "$ID" ]; then
    codesign --force --identifier local.pgmanagerrt --sign "$ID" "$APP"
fi
echo "Lista: $PWD/$APP"
