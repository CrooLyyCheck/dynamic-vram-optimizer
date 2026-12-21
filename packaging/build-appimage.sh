#!/usr/bin/env bash
# Build the Ubuntu GTK AppDir and then package it with upstream appimagetool.
set -euo pipefail

src="$(cd "$(dirname "$0")/.." && pwd)"
build="$(realpath "${DVO_BUILD_ROOT:?Set DVO_BUILD_ROOT to the Ubuntu build environment}")"
tool="$(realpath "${APPIMAGETOOL:?Set APPIMAGETOOL to the upstream x86_64 appimagetool}")"
runtime="$(realpath "${APPIMAGE_RUNTIME:?Set APPIMAGE_RUNTIME to the upstream type-2 runtime}")"
output="$(realpath -m "${1:-$src/target/Dynamic-VRAM-Optimizer-0.5.6-x86_64.AppImage}")"

export DVO_BUILD_ROOT="$build"
# A UI-only release can reuse the exact previously shipped helper binary.
if [[ -n "${DVO_SERVICE_HELPER:-}" ]]; then
    helper="$(realpath "$DVO_SERVICE_HELPER")"
else
    "$src/packaging/ubuntu-build.sh" cargo build --release --locked --bin dvo-service-helper
    helper="$src/target/noble/release/dvo-service-helper"
fi
digest="$(sha256sum "$helper" | cut -d' ' -f1)"
"$src/packaging/ubuntu-build.sh" /usr/bin/env DVO_HELPER_SHA256="$digest" cargo build --release --locked --bin dynamic-vram-optimizer
root="$build/ubuntu"
stage="$(mktemp -d "$src/target/appimage.XXXXXXXX")"
trap 'rm -rf -- "$stage"' EXIT
appdir="$stage/AppDir"
lib64="usr/lib/x86_64-linux-gnu"
pixbuf="gdk-pixbuf-2.0/2.10.0"
mkdir -p "$appdir/usr/"{bin,lib,share/dvo,share/applications,share/icons/hicolor/256x256/apps}
libdir="$appdir/usr/lib"
install -m644 "$helper" "$appdir/usr/bin/dvo-service-helper"
install -m755 "$src/target/noble/release/dynamic-vram-optimizer" "$appdir/usr/bin/"
"$src/packaging/ubuntu-build.sh" cc -O2 -Wall -Wextra -o /src/target/noble/dvo-host-gtk /src/packaging/host-gtk.c -ldl
install -m755 "$src/target/noble/dvo-host-gtk" "$appdir/usr/bin/"
install -m755 "$src/packaging/AppRun" "$appdir/AppRun"
install -m644 "$src/packaging/io.dynamic-vram.optimizer.desktop" "$appdir/"
cp "$appdir/io.dynamic-vram.optimizer.desktop" "$appdir/usr/share/applications/"
install -m644 "$src/assets/io.dynamic-vram.optimizer.png" "$appdir/"
ln -s io.dynamic-vram.optimizer.png "$appdir/.DirIcon"
cp "$appdir/io.dynamic-vram.optimizer.png" "$appdir/usr/share/icons/hicolor/256x256/apps/"

# Include the desktop toolkit's transitive runtime libraries, and the loader
# dependencies. glibc and the system GL/Vulkan dispatch stay on the host.
"$src/packaging/ubuntu-build.sh" /bin/bash -c '
    set -e
    ldd /src/target/noble/release/dynamic-vram-optimizer /usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders/*.so
' > "$stage/ldd"
if grep -F 'not found' "$stage/ldd"; then exit 1; fi
while read -r name path; do
    case "$name" in
      ld-linux*|libc.so.*|libm.so.*|libpthread.so.*|libdl.so.*|librt.so.*|libresolv.so.*|libutil.so.*|libnss_*|libGL*.so.*|libEGL*.so.*|libvulkan.so.*|libdrm*.so.*|libgcc_s.so.*|libstdc++.so.*|libwayland-*.so.*|libgbm.so.*)
        continue ;;
    esac
    install -m755 "$root$path" "$libdir/$name"
done < <(awk '/=> \// { print $1, $3 }' "$stage/ldd" | sort -u)
mkdir -p "$libdir/$pixbuf/loaders"
cp -a "$root/$lib64/$pixbuf/loaders/"*.so "$libdir/$pixbuf/loaders/"
"$src/packaging/ubuntu-build.sh" "/$lib64/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders" \
    | sed "s|/$lib64/$pixbuf/|@APPDIR@/usr/lib/$pixbuf/|" > "$appdir/usr/share/dvo/loaders.cache.in"
grep -q '@APPDIR@' "$appdir/usr/share/dvo/loaders.cache.in"

# Include schemas/icon fallbacks without depending on the current system theme.
mkdir -p "$appdir/usr/share/glib-2.0/schemas"
cp "$root/usr/share/glib-2.0/schemas/"*.xml "$appdir/usr/share/glib-2.0/schemas/"
glib-compile-schemas "$appdir/usr/share/glib-2.0/schemas/"
cp -a "$root/usr/share/icons/hicolor/index.theme" "$appdir/usr/share/icons/hicolor/"
cp -a "$root/usr/share/icons/Adwaita" "$appdir/usr/share/icons/"
# Use rules from the same fontconfig release as the bundled library.
mkdir -p "$appdir/etc/fonts/conf.d"
install -m644 "$root/etc/fonts/fonts.conf" "$appdir/etc/fonts/"
for config in "$root/etc/fonts/conf.d/"*.conf; do
    if [[ -L "$config" ]]; then
        target="$(readlink "$config")"
        if [[ "$target" == /* ]]; then config="$root$target"; else config="$(dirname "$config")/$target"; fi
    fi
    [[ ! -f "$config" ]] || install -m644 "$config" "$appdir/etc/fonts/conf.d/"
done
mkdir -p "$appdir/usr/share/locale"
for locale in pl; do
    if [[ -d "$root/usr/share/locale/$locale/LC_MESSAGES" ]]; then
        mkdir -p "$appdir/usr/share/locale/$locale/LC_MESSAGES"
        find "$root/usr/share/locale/$locale/LC_MESSAGES" -name 'gtk40*.mo' \
            -exec cp {} "$appdir/usr/share/locale/$locale/LC_MESSAGES/" \;
    fi
done
mkdir -p "$(dirname "$output")"
staged="$stage/$(basename "$output")"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 nice -n 12 "$tool" --runtime-file "$runtime" --mksquashfs-opt=-processors --mksquashfs-opt=4 "$appdir" "$staged"
APPIMAGE_EXTRACT_AND_RUN=1 "$staged" --version
mv -f -- "$staged" "$output"
