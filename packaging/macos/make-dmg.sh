#!/usr/bin/env bash
# Fabrique LumiDMX.app et l'image disque .dmg (à lancer sur macOS, par GitHub Actions).
# Usage : packaging/macos/make-dmg.sh <version> <binaire universel> <dossier de sortie>
#
# L'application ouvre une fenêtre Terminal qui fait tourner le moteur (journal visible ; fermer la
# fenêtre arrête LumiDMX) et ouvre l'interface dans le navigateur. Les données vont dans
# ~/Library/Application Support/LumiDMX. Application non signée : clic droit › Ouvrir la 1re fois.
set -euo pipefail

VERSION="$1"
BIN="$2"
OUT="$3"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="$(mktemp -d)"
APP="$WORK/LumiDMX.app"

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT"
cp "$BIN" "$APP/Contents/MacOS/lumidmx"
chmod 755 "$APP/Contents/MacOS/lumidmx"

# Lanceur : exécutable principal du paquet .app.
cat > "$APP/Contents/MacOS/LumiDMX" <<'EOF'
#!/bin/bash
DIR="$(cd "$(dirname "$0")" && pwd)"
osascript \
  -e "tell application \"Terminal\" to do script \"clear; '$DIR/lumidmx' --open; exit\"" \
  -e 'tell application "Terminal" to activate'
EOF
chmod 755 "$APP/Contents/MacOS/LumiDMX"

# Icône : jeu de tailles générées depuis l'icône 512 px de l'interface.
ICONSET="$WORK/lumidmx.iconset"
mkdir -p "$ICONSET"
SRC="$ROOT/web/public/icons/icon-512.png"
for s in 16 32 128 256; do
  sips -z $s $s "$SRC" --out "$ICONSET/icon_${s}x${s}.png" > /dev/null
  d=$((s * 2))
  sips -z $d $d "$SRC" --out "$ICONSET/icon_${s}x${s}@2x.png" > /dev/null
done
cp "$SRC" "$ICONSET/icon_512x512.png"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/lumidmx.icns"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>LumiDMX</string>
  <key>CFBundleDisplayName</key><string>LumiDMX</string>
  <key>CFBundleIdentifier</key><string>io.github.sebsegard.lumidmx</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>LumiDMX</string>
  <key>CFBundleIconFile</key><string>lumidmx</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

# Image disque : l'application + un raccourci vers /Applications (glisser-déposer).
STAGE="$WORK/dmg"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
cp "$ROOT/README.md" "$STAGE/LISEZMOI.md"
hdiutil create -volname "LumiDMX ${VERSION}" -srcfolder "$STAGE" -ov -format UDZO \
  "$OUT/lumidmx-${VERSION}-macos-universal.dmg" > /dev/null
echo "$OUT/lumidmx-${VERSION}-macos-universal.dmg"
