#!/bin/bash
# Essai du MIDI sous Linux dans une machine virtuelle : le noyau des machines de GitHub n'a pas le
# séquenceur ALSA. On démarre un noyau Ubuntu ordinaire avec, pour tout système, busybox et LumiDMX ;
# le port virtuel « Midi Through » y est présent, comme sur un PC sans contrôleur branché.
#   packaging/linux/test-midi.sh <exécutable> [ancien exécutable]
# L'ancien (0.4.1), qui se connectait à ses propres ports, sert de témoin : il doit échouer.
set -euo pipefail
work=$(mktemp -d)
cd "$work"
skip() { echo "::warning::MIDI non testé : $1"; exit 0; }

sudo apt-get install -y qemu-system-x86 busybox-static cpio kmod >/dev/null || skip "qemu indisponible"
v=$(apt-cache depends linux-image-generic | sed -n 's/.*Depends: linux-image-\([0-9].*\)/\1/p' | head -1)
apt-get download "linux-image-$v" "linux-modules-$v" "linux-modules-extra-$v" >/dev/null || skip "noyau $v indisponible"
for d in ./*.deb; do dpkg -x "$d" noyau; done
sudo depmod -b noyau "$v"
modprobe -d noyau -S "$v" --show-depends snd-seq-dummy | awk '/^insmod/ {print $2}' >modules
[ -s modules ] || skip "module snd-seq absent du noyau $v"
echo "Noyau $v"

# Lance un exécutable 14 s (sept recherches de contrôleurs) ; écrit la console dans $2.
essai() {
    local r="$work/racine"
    rm -rf "$r"; mkdir -p "$r"/{bin,proc,sys,dev,tmp,modules,usr/share,etc}
    cp /bin/busybox "$r/bin/"
    cp "$1" "$r/lumidmx"; chmod +x "$r/lumidmx"
    ldd "$1" | grep -o '/[^ ]*' | while read -r l; do cp --parents -L "$l" "$r"; done
    cp -rL /usr/share/alsa "$r/usr/share/"
    local i=10
    while read -r m; do cp "$m" "$r/modules/$i.ko"; i=$((i + 1)); done <modules
    cat >"$r/init" <<'INIT'
#!/bin/busybox sh
/bin/busybox --install -s /bin
export PATH=/bin
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t devtmpfs dev /dev
ifconfig lo 127.0.0.1 up
for m in /modules/*.ko; do insmod $m; done
/lumidmx --port 8099 --no-https --data /tmp >/tmp/log 2>&1 &
sleep 14
cat /tmp/log
echo MIDI-DEBUT
cat /proc/asound/seq/clients
echo MIDI-FIN
poweroff -f
INIT
    chmod +x "$r/init"
    (cd "$r" && find . | cpio -o -H newc 2>/dev/null | gzip -1) >"$work/initrd"
    sudo timeout 180 qemu-system-x86_64 -accel kvm -accel tcg -m 1024 -nographic -no-reboot \
        -kernel "$(ls noyau/boot/vmlinuz-*)" -initrd "$work/initrd" \
        -append "console=ttyS0 quiet panic=-1" </dev/null >"$2" 2>&1 || true
    tr -d '\r' <"$2" >"$2.txt"
}
clients() { sed -n '/^MIDI-DEBUT/,/^MIDI-FIN/p' "$1.txt" | grep -c '^Client.*"lumidmx' || true; }

essai "$1" nouveau
cat nouveau.txt
grep -q '^MIDI-FIN' nouveau.txt || { echo "::error::la machine virtuelle n'est pas allée au bout"; exit 1; }
n=$(clients nouveau)
if [ "$n" -lt 1 ] || [ "$n" -gt 3 ] || grep -q "Cannot allocate memory" nouveau.txt; then
    echo "::error::$n connexions MIDI après 14 s (1 à 3 attendues)"; exit 1
fi
message="MIDI Linux : $n connexion(s) après 14 s"

if [ -n "${2:-}" ]; then
    essai "$2" ancien
    a=$(clients ancien)
    sed -n '/^MIDI-DEBUT/,/^MIDI-FIN/p' ancien.txt | grep '^Client' | head -20
    [ "$a" -gt 3 ] || { echo "::error::le témoin n'a que $a connexions : l'essai ne prouve rien"; exit 1; }
    message="$message ; témoin 0.4.1 : $a"
fi
echo "::notice::$message"
