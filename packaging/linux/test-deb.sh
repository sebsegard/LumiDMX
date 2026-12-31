#!/bin/bash
# Essai du paquet .deb (GitHub Actions, ou à la main sur une machine Ubuntu / Debian de test) :
# installation, démarrage, règle USB, et connexions MIDI qui ne doivent pas se multiplier.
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

echo "== Séquenceur MIDI (ALSA)"
if ! sudo modprobe -a snd-seq snd-seq-dummy 2>/dev/null; then
    sudo apt-get install -y "linux-modules-extra-$(uname -r)" >/dev/null 2>&1 || true
    sudo modprobe -a snd-seq snd-seq-dummy || true
fi
midi=0
if [ -e /dev/snd/seq ]; then midi=1; sudo chmod a+rw /dev/snd/seq; fi

echo "== Démarrage"
lumidmx --port 8099 --no-https --data "$data" >"$log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
sleep 14 # sept recherches de contrôleurs MIDI
curl -fsS http://localhost:8099/ | grep -qi "<title>LumiDMX"
if [ $midi = 1 ]; then
    n=$(grep -c '"lumidmx' /proc/asound/seq/clients || true)
    grep '^Client' /proc/asound/seq/clients
    echo "clients MIDI de LumiDMX : $n"
    # Une entrée (« Midi Through ») et au plus la recherche en cours.
    if [ "$n" -gt 3 ] || [ "$n" -lt 1 ] || grep -q "Cannot allocate memory" "$log"; then
        cat "$log"; echo "nombre de connexions MIDI anormal"; exit 1
    fi
else
    echo "::warning::pas de séquenceur ALSA sur cette machine : MIDI non testé"
fi
cat "$log"

echo "== Désinstallation"
kill $pid
sudo apt-get remove -y lumidmx >/dev/null
test ! -e "$rule"
echo "Paquet .deb : OK"
