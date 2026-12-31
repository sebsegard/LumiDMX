#!/bin/bash
# Essai du paquet .deb (GitHub Actions, ou à la main sur une machine Ubuntu / Debian de test) :
# installation, démarrage, règle USB, désinstallation. Le MIDI a son propre essai : test-midi.sh.
#   packaging/linux/test-deb.sh dist/lumidmx_X.Y.Z_amd64.deb
set -euo pipefail
deb=$(realpath "$1")
data=$(mktemp -d)
log="$data/log.txt"

echo "== Installation"
sudo apt-get install -y "$deb"
lumidmx --version
test -f /usr/share/applications/lumidmx.desktop

echo "== Règle USB"
rule=/usr/lib/udev/rules.d/70-lumidmx.rules
test -f "$rule"
# udevadm test relit toutes les règles et signale les lignes invalides.
if sudo udevadm test /sys/class/mem/null 2>&1 | grep "70-lumidmx" | grep -iE "invalid|unknown|error|ignor"; then
    echo "règle USB refusée par udev"; exit 1
fi

echo "== Démarrage"
lumidmx --port 8099 --no-https --data "$data" >"$log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
sleep 5
curl -fsS http://localhost:8099/ | grep -qi "<title>LumiDMX"
cat "$log"

echo "== Désinstallation"
kill $pid
sudo apt-get remove -y lumidmx >/dev/null
test ! -e "$rule"
echo "Paquet .deb : OK"
