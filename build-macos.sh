#!/bin/sh
# Compila app-core, genera los enlaces Swift y monta SQLManager (SwiftUI).
# Con Xcode genera además AppCore.xcframework; sin él, enlaza la biblioteca.
set -e
cd "$(dirname "$0")"
OUT=target/macos
APP=dist/SQLManager.app
rm -rf "$OUT" "$APP"
mkdir -p "$OUT/bindings" "$OUT/include" "$APP/Contents/MacOS"

export MACOSX_DEPLOYMENT_TARGET=14.0
cargo build --release -p app-core
cargo run --release -p uniffi-bindgen -- generate --library target/release/libapp_core.dylib --language swift --out-dir "$OUT/bindings" 2>/dev/null ||
  cargo run --release -p uniffi-bindgen -- generate target/release/libapp_core.a --language swift --out-dir "$OUT/bindings"

cp "$OUT"/bindings/*.h "$OUT/include/"
cat "$OUT"/bindings/*.modulemap > "$OUT/include/module.modulemap"
LIB="$PWD/target/release/libapp_core.a"

if xcodebuild -version >/dev/null 2>&1; then
  xcodebuild -create-xcframework -library "$LIB" -headers "$OUT/include" -output "$OUT/AppCore.xcframework"
fi

swiftc -O -parse-as-library -swift-version 5 -target "$(uname -m)-apple-macosx14.0" \
  -I "$OUT/include" "$OUT"/bindings/*.swift app-macos/Sources/*.swift "$LIB" \
  -framework Security -framework CoreFoundation -framework SystemConfiguration -liconv \
  -o "$APP/Contents/MacOS/SQLManager"

cp app-macos/Info.plist "$APP/Contents/Info.plist"
mkdir -p "$APP/Contents/Resources"
cp assets/AppIcon.icns "$APP/Contents/Resources/"
# Con estas carpetas, macOS muestra sus propios menús y diálogos en ese idioma.
for language in es en; do
  mkdir -p "$APP/Contents/Resources/$language.lproj"
  printf 'CFBundleName = "SQLManager";\n' > "$APP/Contents/Resources/$language.lproj/InfoPlist.strings"
done
codesign --force -s - "$APP"
echo "Listo: $APP"
