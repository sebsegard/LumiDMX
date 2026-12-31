#!/usr/bin/env bash
# Compile le moteur pour Android et fabrique l'application (.apk), sans Gradle.
#   packaging/android/make-apk.sh <version> <dossier de sortie>
# Il faut : ANDROID_HOME (SDK, plateforme 34 ou plus), ANDROID_NDK_HOME, Java 17, et l'interface web compilée.
# Signature : clé du fichier $LUMIDMX_KEYSTORE (mot de passe $LUMIDMX_KEYSTORE_PASS), sinon clé jetable :
# une application signée par une autre clé ne se met pas à jour, il faut désinstaller l'ancienne.
set -euo pipefail
version=$1
out=$(mkdir -p "$2" && cd "$2" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
api=26

tools=$(ls -d "$ANDROID_HOME"/build-tools/3[4-9].* | sort -V | tail -1)
platform=$(ls -d "$ANDROID_HOME"/platforms/android-3[4-9] | sort -V | tail -1)
llvm=$(ls -d "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/ | head -1)
echo "SDK : $tools ; $platform ; NDK : $ANDROID_NDK_HOME"

# Moteur : une bibliothèque par type de processeur (x86_64 : émulateurs et quelques Chromebooks).
cd "$root"
while read -r target abi clang sysroot; do
    env=${target//-/_}
    export "CC_$env=$llvm/bin/$clang$api-clang" "CXX_$env=$llvm/bin/$clang$api-clang++" "AR_$env=$llvm/bin/llvm-ar"
    up=${env^^}
    export "CARGO_TARGET_${up}_LINKER=$llvm/bin/$clang$api-clang"
    # Pages mémoire de 16 Ko (appareils récents) ; bibliothèque C++ de la sortie audio (oboe), que oboe-sys
    # ne lie pas ; un symbole manquant arrête la compilation au lieu de faire planter l'application.
    export "CARGO_TARGET_${up}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-lc++_static -C link-arg=-lc++abi -C link-arg=-Wl,--no-undefined"
    cargo rustc --release --lib --crate-type cdylib --target "$target"
    mkdir -p "$work/apk/lib/$abi"
    cp "target/$target/release/liblumidmx.so" "$work/apk/lib/$abi/"
    # Bibliothèque C++ partagée du NDK, si une dépendance la demande.
    needed=$("$llvm/bin/llvm-readelf" -d "target/$target/release/liblumidmx.so" | grep NEEDED)
    echo "$abi :" $(sed 's/.*\[\(.*\)\]/\1/' <<<"$needed")
    if [[ $needed == *'libc++_shared'* ]]; then
        cp "$llvm/sysroot/usr/lib/$sysroot/libc++_shared.so" "$work/apk/lib/$abi/"
    fi
done <<'CIBLES'
aarch64-linux-android arm64-v8a aarch64-linux-android aarch64-linux-android
armv7-linux-androideabi armeabi-v7a armv7a-linux-androideabi arm-linux-androideabi
x86_64-linux-android x86_64 x86_64-linux-android x86_64-linux-android
CIBLES

# Numéro interne croissant : 0.5.0 → 500 ; il ne tient pas compte du suffixe « -dev ».
IFS=. read -r a b c <<<"${version%%-*}"
code=$((a * 10000 + b * 100 + c))

# Icône : celle de LumiDMX sur fond orange, pour la distinguer de la télécommande (fond noir).
mkdir -p "$work/res/drawable-nodpi" "$work/res/drawable" "$work/classes"
cp web/public/icons/icon-512.png "$work/res/drawable-nodpi/logo.png"
cp "$here/icon.xml" "$work/res/drawable/icon.xml"
"$tools/aapt2" compile --dir "$work/res" -o "$work/res.zip"
"$tools/aapt2" link -I "$platform/android.jar" --manifest "$here/AndroidManifest.xml" \
    --version-code "$code" --version-name "$version" -o "$work/base.apk" "$work/res.zip"
javac -encoding UTF-8 -nowarn --release 11 -classpath "$platform/android.jar" -d "$work/classes" "$here"/java/*.java
"$tools/d8" --release --min-api $api --lib "$platform/android.jar" --output "$work/apk" \
    $(find "$work/classes" -name '*.class')
(cd "$work/apk" && zip -q -r "$work/base.apk" classes.dex lib)
"$tools/zipalign" -f -P 16 4 "$work/base.apk" "$work/aligned.apk" 2>/dev/null || "$tools/zipalign" -f -p 4 "$work/base.apk" "$work/aligned.apk"

if [ -z "${LUMIDMX_KEYSTORE:-}" ]; then
    echo "Clé de signature jetable"
    LUMIDMX_KEYSTORE=$work/essai.p12
    export LUMIDMX_KEYSTORE_PASS=lumidmx-essai
    keytool -genkeypair -keystore "$LUMIDMX_KEYSTORE" -storetype PKCS12 -storepass "$LUMIDMX_KEYSTORE_PASS" \
        -alias lumidmx -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=LumiDMX essai" 2>/dev/null
fi
apk="$out/lumidmx-$version-android.apk"
"$tools/apksigner" sign --ks "$LUMIDMX_KEYSTORE" --ks-pass env:LUMIDMX_KEYSTORE_PASS --out "$apk" "$work/aligned.apk"
rm -f "$apk.idsig"
"$tools/apksigner" verify "$apk"
ls -l "$apk"
unzip -l "$apk" | grep -E "lib/|dex"
