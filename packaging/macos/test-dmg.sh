#!/bin/bash
# Essai de l'image disque macOS (par GitHub Actions) : contenu, signature locale, démarrage, et
# contrôleur MIDI branché pendant que LumiDMX tourne (simulé par une source MIDI virtuelle).
#   packaging/macos/test-dmg.sh <image.dmg> [ancien exécutable]
# L'ancien (0.4.1) est lancé à titre de comparaison, sans faire échouer l'essai.
# Non couverts, à voir sur un vrai Mac : première ouverture (Gatekeeper), Open DMX, autorisations.
set -euo pipefail
work=$(mktemp -d)
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; hdiutil detach "$work/image" >/dev/null 2>&1 || true' EXIT

echo "== Copie de l'application"
mkdir "$work/image"
hdiutil attach "$1" -nobrowse -noautoopen -readonly -mountpoint "$work/image" >/dev/null
ditto "$work/image/LumiDMX.app" "$work/LumiDMX.app"
codesign --verify --deep --strict --verbose=2 "$work/LumiDMX.app"
plutil -lint "$work/LumiDMX.app/Contents/Info.plist"
engine="$work/LumiDMX.app/Contents/MacOS/lumidmx-engine"
"$engine" --version

cat >"$work/faux.swift" <<'SWIFT'
import CoreMIDI
import Foundation
var client = MIDIClientRef()
var source = MIDIEndpointRef()
let a = MIDIClientCreate("essai" as CFString, nil, nil, &client)
let b = MIDISourceCreate(client, "Faux controleur" as CFString, &source)
print("client \(a), source \(b)")
RunLoop.current.run(until: Date(timeIntervalSinceNow: 600))
SWIFT
swiftc "$work/faux.swift" -o "$work/faux"

# essai <exécutable> <port> <avant|après> : le faux contrôleur apparaît avant ou après le démarrage.
essai() {
    local log="$work/$2.log" p f
    if [ "$3" = avant ]; then "$work/faux" & f=$!; pids+=($f); sleep 4; fi
    "$1" --port "$2" --no-https --data "$work/donnees$2" >"$log" 2>&1 &
    p=$!; pids+=($p)
    sleep 8
    curl -fsS "http://localhost:$2/" | grep -qi "<title>LumiDMX" || { cat "$log"; echo "::error::l'interface ne répond pas"; exit 1; }
    if [ "$3" != avant ]; then "$work/faux" & f=$!; pids+=($f); sleep 10; fi
    kill $p $f; wait $p $f 2>/dev/null || true
    cat "$log" >&2
    grep -q "entrée MIDI connectée : Faux controleur" "$log"
}

echo "== Contrôleur présent au démarrage"
if ! essai "$engine" 8097 avant; then
    echo "::warning::Mac : pas de MIDI sur cette machine, branchement à chaud non testé"
    exit 0
fi
echo "== Contrôleur branché après le démarrage"
if essai "$engine" 8098 après; then ok=oui; else ok=non; fi
old="non essayé"
if [ -n "${2:-}" ]; then
    echo "== Comparaison avec l'ancien"
    if essai "$2" 8099 après; then old=oui; else old=non; fi
fi
echo "::notice::Mac, contrôleur MIDI branché à chaud détecté : $ok (0.4.1 : $old)"
[ $ok = oui ]
