#!/usr/bin/env bash
# Builds the Linux release packages (.deb, .AppImage) in an Ubuntu 22.04 container and checks that nothing
# in them needs a glibc newer than 2.35.
#
#   scripts/release/linux/build.sh            # output: release/linux/
#
# Needs Docker (user in the docker group). The working tree is copied as it is, uncommitted changes
# included. The cargo registry, the target folder and downloads live in Docker volumes named
# termworker-*; `docker volume rm` them to start clean.
#
# Inside the container (--inside): cargo build --release, cargo deb (metadata in crates/tw-app/Cargo.toml),
# and the AppImage: the binary, TermWorker.desktop, the icons, the notices and, from Ubuntu 22.04, the
# libxkbcommon libraries that AppRun uses only when the system has none. appimagetool, the AppImage runtime
# and the three .deb files are downloaded at fixed versions and checked against the SHA-256 values below.
set -euo pipefail

MAX_GLIBC=2.35
IMAGE=termworker-build:ubuntu22.04

if [[ "${1:-}" != "--inside" ]]; then
    here=$(cd "$(dirname "$0")" && pwd)
    repo=$(cd "$here/../../.." && pwd)
    out="$repo/release/linux"
    mkdir -p "$out"

    docker build -t "$IMAGE" --build-arg UID="$(id -u)" --build-arg GID="$(id -g)" "$here"
    docker run --rm \
        -v "$repo:/src:ro" \
        -v "$out:/out" \
        -v termworker-work:/home/twbuild/work \
        -v termworker-cargo:/home/twbuild/.cargo/registry \
        -v termworker-cache:/home/twbuild/.cache \
        -e APPIMAGE_EXTRACT_AND_RUN=1 \
        "$IMAGE" bash /src/scripts/release/linux/build.sh --inside
    echo
    ls -l "$out"
    exit 0
fi

# ---- inside the container ----
die() { echo "error: $*" >&2; exit 1; }

# appimagetool and the type 2 AppImage runtime it embeds (passed with --runtime-file). SHA-256 as published
# with the GitHub release assets (the same files BLEWorker uses).
APPIMAGETOOL_VERSION="1.9.1"
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
RUNTIME_VERSION="20251108"
RUNTIME_URL="https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VERSION/runtime-x86_64"
RUNTIME_SHA256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"

# Libraries bundled in the AppImage (see packaging/linux/AppRun): Ubuntu 22.04 (jammy) main.
# SHA-256 from the jammy Packages index (signed by the Ubuntu archive key).
UBUNTU_POOL="http://archive.ubuntu.com/ubuntu/pool/main"
BUNDLED_DEBS=(
    # package            version         pool path                                                 sha256                                                             library
    "libxkbcommon0       1.4.0-1         libx/libxkbcommon/libxkbcommon0_1.4.0-1_amd64.deb         a0470edb237d52b71ad41f755c043164abed01423585ed5ea19525b3baaf84f7 libxkbcommon.so.0"
    "libxkbcommon-x11-0  1.4.0-1         libx/libxkbcommon/libxkbcommon-x11-0_1.4.0-1_amd64.deb    e29c40fab6e0f055218aee4c7e60cd61ea82283229d7ac7ac02e226e92a5b0d5 libxkbcommon-x11.so.0"
    "libxcb-xkb1         1.14-3ubuntu3   libx/libxcb/libxcb-xkb1_1.14-3ubuntu3_amd64.deb           4cf69af3ff6a60b63f9f6ea6e7d27471114c6bcbcf3f981f7b88f361029e5eb8 libxcb-xkb.so.1"
)

rsync -a --delete \
    --exclude=.git --exclude=/dist --exclude=/release --exclude=/target \
    /src/ ./
CACHE=/home/twbuild/.cache/termworker-packaging
mkdir -p "$CACHE" dist

version=$(sed -n '/^\[package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p}' crates/tw-app/Cargo.toml | head -1)
[[ -n $version ]] || die "no version in crates/tw-app/Cargo.toml"
echo "== TermWorker $version (glibc $MAX_GLIBC or newer)"

# fetch <url> <sha256> <file>: download once into the cache, verify every time.
fetch() {
    local url="$1" sha="$2" file="$3"
    if [ -f "$file" ] && echo "$sha  $file" | sha256sum --check --status; then
        return
    fi
    echo "   downloading $url"
    mkdir -p "$(dirname "$file")"
    rm -f "$file" "$file.part"
    curl -fsSL --retry 3 -o "$file.part" "$url"
    echo "$sha  $file.part" | sha256sum --check --status || { rm -f "$file.part"; die "SHA-256 mismatch: $url"; }
    mv "$file.part" "$file"
}

# Highest GLIBC_x.y symbol version a file needs (empty if none).
glibc_of() { objdump -T "$1" 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1 || true; }
check_glibc() {
    local v
    v=$(glibc_of "$1")
    [[ -n "$v" ]] || { echo "   $(basename "$1"): no glibc symbols"; return 0; }
    if [[ "$(printf '%s\n%s\n' "$v" "$MAX_GLIBC" | sort -V | tail -1)" != "$MAX_GLIBC" ]]; then
        die "$1 needs glibc $v (at most $MAX_GLIBC allowed)"
    fi
    echo "   $(basename "$1"): glibc $v"
}

echo "== Checks"
node scripts/gen-third-party-notices.mjs --check
# A BOM in Cargo.toml breaks cargo-deb ("no version"); Cargo.toml and *.rs must be BOM-free.
bom_files=$(find . -path ./target -prune -o \( -name Cargo.toml -o -name '*.rs' \) -type f -print0 \
    | xargs -0 -r grep -l -m1 -P '^\xEF\xBB\xBF' || true)
[[ -z $bom_files ]] || die "these files start with a UTF-8 BOM (EF BB BF): $bom_files"

# Path hiding: no build-container path (/home/twbuild/..., cargo and rustup folders) in the binary. Same idea as
# installer/build.ps1. rustc applies the LAST matching --remap-path-prefix, so the target folder (inside the
# work folder) comes after the work folder. Rust sources go through RUSTFLAGS; the C sources (QuickJS in
# rquickjs-sys: assert() and __FILE__) through -ffile-prefix-map in the cc crate's flag variables. The cc crate
# reads CFLAGS_<target with underscores> first, then CFLAGS, so both are set to the same value.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CFLAGS CXXFLAGS HOST_CFLAGS HOST_CXXFLAGS TARGET_CFLAGS TARGET_CXXFLAGS
work=$(pwd -P)
cargo_home=${CARGO_HOME:-$HOME/.cargo}
rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
target_dir=${CARGO_TARGET_DIR:-$work/target}
remap=(
    "$cargo_home/registry=/cargo/registry"
    "$cargo_home/git=/cargo/git"
    "$cargo_home=/cargo"
    "$rustup_home=/rustup"
    "$work=/build"
    "$target_dir=/target"
)
rustflags="" cflags=""
for m in "${remap[@]}"; do
    [[ $m != *" "* ]] || die "folder path has a space and cannot be hidden: $m"
    rustflags+=" --remap-path-prefix=$m"
    cflags+=" -ffile-prefix-map=$m"
done
export RUSTFLAGS="${rustflags# }"
export CFLAGS="${cflags# }" CXXFLAGS="${cflags# }"
export CFLAGS_x86_64_unknown_linux_gnu="${cflags# }" CXXFLAGS_x86_64_unknown_linux_gnu="${cflags# }"
echo "== path hiding"
printf '   --remap-path-prefix=<...>=%s\n' /cargo/registry /cargo/git /cargo /rustup /build /target

# scan_paths <file>...: fails when a file contains /home/, .cargo, rustup or the account name (case-insensitive,
# like the check in installer/build.ps1). Prints the count of each.
scan_paths() {
    local f needle n bad=0
    for f in "$@"; do
        for needle in /home/ .cargo rustup "$(id -un)"; do
            n=$( { grep -a -o -i -F -e "$needle" "$f" || true; } | wc -l)
            if (( n > 0 )); then
                echo "   $f: '$needle': $n" >&2
                bad=1
            fi
        done
        echo "   $(basename "$f"): scanned"
    done
    (( bad == 0 )) || die "build paths found in the binary (see counts above)"
}

echo "== Release build"
cargo build --release --locked -p tw-app -p tw-bind69
bin=target/release/termworker
helper=target/release/termworker-bind69
check_glibc "$bin"
check_glibc "$helper"
echo "== Path scan (binaries)"
scan_paths "$bin"
scan_paths "$helper"

echo "== .deb"
rm -f dist/*.deb
cargo deb -p tw-app --no-build --output "dist/TermWorker-$version-linux-x64.deb"
deb="dist/TermWorker-$version-linux-x64.deb"
dpkg-deb --field "$deb" Package Version Depends
deb_list=$(dpkg-deb -c "$deb")
awk '{print "   " $1, $3, $6}' <<<"$deb_list"
# The deb must have the 0.3.2 names, the port 69 helper and the setcap script.
for p in ./usr/bin/termworker ./usr/lib/TermWorker/termworker-bind69 ./usr/share/applications/TermWorker.desktop ./usr/lib/TermWorker/THIRD-PARTY-NOTICES.txt; do
    grep -q " $p$" <<<"$deb_list" || die "$p is not in the .deb"
done
[[ $(dpkg-deb --field "$deb" Package) == term-worker ]] || die "package name is not term-worker"
postinst=$(dpkg-deb -I "$deb" postinst)
# The capability goes to the helper only; the main program must never get one (the portal's file
# dialogs fail for a non-dumpable process).
grep -q 'setcap cap_net_bind_service=+ep /usr/lib/TermWorker/termworker-bind69' <<<"$postinst" || die "postinst does not setcap the helper"
grep -q 'setcap -r /usr/bin/termworker' <<<"$postinst" || die "postinst does not clear the main program"
[[ $(grep -c '=+ep' <<<"$postinst") == 1 ]] || die "postinst grants a capability to something else"

echo "== AppImage"
fetch "$APPIMAGETOOL_URL" "$APPIMAGETOOL_SHA256" "$CACHE/appimagetool-$APPIMAGETOOL_VERSION-x86_64.AppImage"
fetch "$RUNTIME_URL" "$RUNTIME_SHA256" "$CACHE/runtime-$RUNTIME_VERSION-x86_64"
chmod +x "$CACHE/appimagetool-$APPIMAGETOOL_VERSION-x86_64.AppImage"

APPDIR="$CACHE/AppDir"
DOC="$APPDIR/usr/lib/TermWorker"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/metainfo" "$DOC/bundled"
cp "$bin" "$APPDIR/usr/bin/"
install -m 755 packaging/linux/AppRun "$APPDIR/AppRun"
cp packaging/linux/TermWorker.desktop "$APPDIR/"
cp packaging/linux/TermWorker.desktop "$APPDIR/usr/share/applications/"
# appimagetool 1.9.1 looks for (and validates) <desktop id>.appdata.xml, the older AppStream name.
cp packaging/linux/com.dhplab.termworker.metainfo.xml "$APPDIR/usr/share/metainfo/com.dhplab.termworker.appdata.xml"
cp crates/tw-app/assets/app-icon/termworker-icon-512.png "$APPDIR/termworker.png"
for n in 32 128 512; do
    install -D -m 644 "crates/tw-app/assets/app-icon/termworker-icon-$n.png" \
        "$APPDIR/usr/share/icons/hicolor/${n}x${n}/apps/termworker.png"
done
cp LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.txt "$DOC/"
# Licences of the components inside the AppImage type 2 runtime (the start of the AppImage file).
mkdir -p "$DOC/appimage-runtime"
cp packaging/linux/appimage-runtime/*.txt "$DOC/appimage-runtime/"

{
    echo "Libraries bundled in the TermWorker AppImage, in usr/lib/."
    echo "Taken unmodified from the Ubuntu 22.04 LTS (jammy) packages below. AppRun uses them only"
    echo "when the system has no libxkbcommon-x11.so.0. Each package's copyright file is in"
    echo "bundled/<package>/copyright."
    echo
    echo "The AppImage file itself starts with the AppImage type 2 runtime $RUNTIME_VERSION (not part of"
    echo "usr/lib). It is a statically linked program with its own components (libfuse, squashfuse,"
    echo "zstd, zlib, musl libc, mimalloc). Their licences and sources are in appimage-runtime/"
    echo "(start with appimage-runtime/README.txt)."
    echo
    printf '%-20s %-16s %s\n' "Package" "Version" "File"
} >"$DOC/BUNDLED-LIBRARIES.txt"
for entry in "${BUNDLED_DEBS[@]}"; do
    read -r pkg ver pool sha lib <<<"$entry"
    debf="$CACHE/debs/$(basename "$pool")"
    fetch "$UBUNTU_POOL/$pool" "$sha" "$debf"
    x="$CACHE/debs/$pkg"
    rm -rf "$x"
    dpkg-deb -x "$debf" "$x"
    [ "$(dpkg-deb --field "$debf" Version)" = "$ver" ] || die "$debf is not version $ver"
    cp -L "$x/usr/lib/x86_64-linux-gnu/$lib" "$APPDIR/usr/lib/$lib"
    check_glibc "$APPDIR/usr/lib/$lib"
    [ -f "$x/usr/share/doc/$pkg/copyright" ] || die "$pkg has no usr/share/doc/$pkg/copyright"
    install -D -m 644 "$x/usr/share/doc/$pkg/copyright" "$DOC/bundled/$pkg/copyright"
    printf '%-20s %-16s %s\n' "$pkg" "$ver" "usr/lib/$lib" >>"$DOC/BUNDLED-LIBRARIES.txt"
    rm -rf "$x"
done

appimage="dist/TermWorker-$version-linux-x64.AppImage"
rm -f "$appimage"
ARCH=x86_64 VERSION="$version" APPIMAGE_EXTRACT_AND_RUN=1 \
    "$CACHE/appimagetool-$APPIMAGETOOL_VERSION-x86_64.AppImage" \
    --runtime-file "$CACHE/runtime-$RUNTIME_VERSION-x86_64" "$APPDIR" "$appimage"
rm -rf "$APPDIR"

# Every ELF file the AppImage carries needs glibc 2.35 at most (the runtime is static).
tmp=$(mktemp -d)
(cd "$tmp" && "$OLDPWD/$appimage" --appimage-extract >/dev/null)
while IFS= read -r -d '' f; do
    if [[ $(file -b "$f") == ELF* ]]; then check_glibc "$f"; fi
done < <(find "$tmp/squashfs-root" -type f -print0)
# Every ELF file in the AppImage: no build paths either.
while IFS= read -r -d '' f; do
    if [[ $(file -b "$f") == ELF* ]]; then scan_paths "$f"; fi
done < <(find "$tmp/squashfs-root" -type f -print0)
rm -rf "$tmp"

# Release file names: TermWorker-<version>-linux-x64.<ext> (DECISIONS 2026-12-01).
rm -f /out/*.deb /out/*.AppImage
cp "$deb" "$appimage" /out/
(cd /out && sha256sum ./*.deb ./*.AppImage > SHA256SUMS)
echo "== Done"
ls -l /out
