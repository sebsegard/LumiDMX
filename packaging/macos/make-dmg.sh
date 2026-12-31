#!/usr/bin/env bash
# Fabrique LumiDMX.app et l'image disque .dmg (à lancer sur macOS, par GitHub Actions).
# Usage : packaging/macos/make-dmg.sh <version> <binaire universel> <dossier de sortie>
#
# L'application ouvre une fenêtre Terminal qui fait tourner le moteur (journal visible ; fermer la
# fenêtre arrête LumiDMX) et ouvre l'interface dans le navigateur. Les données vont dans
# ~/Library/Application Support/LumiDMX. Application sans signature Apple : la 1re fois, accord à donner
# dans Réglages › Confidentialité et sécurité (clic droit › Ouvrir avant macOS 15).
set -euo pipefail

VERSION="$1"
BIN="$2"
OUT="$3"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="$(mktemp -d)"
APP="$WORK/LumiDMX.app"

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT"
# Le moteur porte un nom distinct du lanceur : le système de fichiers de macOS ne distingue pas
# les majuscules, et « lumidmx » était écrasé par le lanceur « LumiDMX » (0.1.1, 0.2.0).
cp "$BIN" "$APP/Contents/MacOS/lumidmx-engine"
chmod 755 "$APP/Contents/MacOS/lumidmx-engine"

# Lanceur : exécutable principal du paquet .app.
cat > "$APP/Contents/MacOS/LumiDMX" <<'EOF'
#!/bin/bash
DIR="$(cd "$(dirname "$0")" && pwd)"
osascript \
  -e "tell application \"Terminal\" to do script \"clear; '$DIR/lumidmx-engine' --open; exit\"" \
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
  <key>NSMicrophoneUsageDescription</key><string>Son en direct : caler les effets sur la musique.</string>
  <key>NSAppleEventsUsageDescription</key><string>Ouvrir la fenêtre Terminal qui fait tourner LumiDMX.</string>
</dict>
</plist>
EOF

# Signature locale (sans compte Apple) : sans elle, macOS peut annoncer une application
# « endommagée ». Elle n'évite pas l'accord à donner à la première ouverture.
codesign --force --sign - "$APP/Contents/MacOS/lumidmx-engine"
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP"

# Image disque : l'application + un raccourci vers /Applications (glisser-déposer).
STAGE="$WORK/dmg"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
cp "$ROOT/README.md" "$STAGE/LISEZMOI.md"
echo "Contenu de l'image :"
du -sh "$STAGE"/*

# En deux temps (image vide de taille connue, remplie, puis compressée) : taille et contenu
# maîtrisés, puis vérifiés ci-dessous.
DMG="$OUT/lumidmx-${VERSION}-macos-universal.dmg"
RW="$WORK/rw.dmg"
MNT="$WORK/mnt"
SIZE_MB=$(( $(du -sm "$STAGE" | cut -f1) + 20 ))
hdiutil create -size "${SIZE_MB}m" -fs HFS+ -volname "LumiDMX ${VERSION}" -ov "$RW"
mkdir -p "$MNT"
hdiutil attach "$RW" -nobrowse -noautoopen -mountpoint "$MNT"
ditto "$STAGE" "$MNT"
sync
hdiutil detach "$MNT"
rm -f "$DMG"
hdiutil convert "$RW" -format UDZO -o "$DMG"

# Vérification : l'image finale doit contenir le programme universel (sinon l'étape échoue).
CHECK="$WORK/check"
mkdir -p "$CHECK"
hdiutil attach "$DMG" -nobrowse -noautoopen -readonly -mountpoint "$CHECK"
ls -la "$CHECK" "$CHECK/LumiDMX.app/Contents/MacOS"
test -x "$CHECK/LumiDMX.app/Contents/MacOS/LumiDMX"
test -x "$CHECK/LumiDMX.app/Contents/MacOS/lumidmx-engine"
lipo -info "$CHECK/LumiDMX.app/Contents/MacOS/lumidmx-engine"
hdiutil detach "$CHECK"
BYTES=$(stat -f%z "$DMG")
if [ "$BYTES" -lt 1000000 ]; then
  echo "image disque trop petite ($BYTES octets) : le programme n'y est pas" >&2
  exit 1
fi
echo "$DMG ($BYTES octets)"
