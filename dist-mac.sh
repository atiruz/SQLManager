#!/bin/sh
# Empaqueta dist/SQLManager.app (ver build-macos.sh) en un .dmg con fondo e
# instrucciones. La posición de los iconos la guarda el Finder: la primera vez
# macOS puede pedir permiso para controlarlo.
set -e
cd "$(dirname "$0")"
APP=dist/SQLManager.app
[ -d "$APP" ] || { echo "Falta $APP: ejecute ./build-macos.sh" >&2; exit 1; }
VERSION=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\).*/\1/p' app-egui/Cargo.toml)
VOLUME="SQLManager $VERSION"
OUT="dist/release/SQLManager-$VERSION-macos-$(uname -m).dmg"
TMP=$(mktemp -d)
MOUNT="/Volumes/$VOLUME"
[ -d "$MOUNT" ] && { echo "Expulse primero el volumen «$VOLUME»" >&2; exit 1; }
trap 'hdiutil detach -quiet "$MOUNT" 2>/dev/null || true; rm -rf "$TMP"' EXIT

mkdir -p "$TMP/root/.background" dist/release
swift assets/fondo-dmg.swift "$TMP/1x.png" 1
swift assets/fondo-dmg.swift "$TMP/2x.png" 2
tiffutil -cathidpicheck "$TMP/1x.png" "$TMP/2x.png" -out "$TMP/root/.background/fondo.tiff" >/dev/null
ditto "$APP" "$TMP/root/SQLManager.app"
ln -s /Applications "$TMP/root/Applications"
hdiutil create -quiet -volname "$VOLUME" -srcfolder "$TMP/root" -fs HFS+ -format UDRW -size 60m "$TMP/rw.dmg"
hdiutil attach -quiet -noautoopen -readwrite "$TMP/rw.dmg"
# El Finder tarda un poco en ver el disco recién montado.
for i in $(seq 1 30); do
    [ "$(osascript -e "tell application \"Finder\" to exists disk \"$VOLUME\"" 2>/dev/null)" = true ] && break
    sleep 1
done

osascript <<APPLESCRIPT
with timeout of 60 seconds
    tell application "Finder"
        tell disk "$VOLUME"
            open
            set current view of container window to icon view
            set toolbar visible of container window to false
            set statusbar visible of container window to false
            -- 28 puntos más de alto por la barra de título.
            set bounds of container window to {200, 120, 840, 568}
            set options to the icon view options of container window
            set arrangement of options to not arranged
            set icon size of options to 112
            set text size of options to 13
            set background picture of options to file ".background:fondo.tiff"
            set position of item "SQLManager.app" of container window to {150, 200}
            set position of item "Applications" of container window to {490, 200}
            close
            open
            delay 2
            close
        end tell
    end tell
end timeout
APPLESCRIPT

sync
sleep 2
rm -rf "$MOUNT/.fseventsd"
hdiutil detach -quiet "$MOUNT"
rm -f "$OUT"
hdiutil convert -quiet "$TMP/rw.dmg" -format UDZO -o "$OUT"
echo "Listo: $OUT"
