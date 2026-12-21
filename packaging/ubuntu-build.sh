#!/usr/bin/env bash
# Run from a source checkout with DVO_BUILD_ROOT pointing to the Ubuntu 24.04
# build environment (ubuntu/, cargo/, rustup/, noble-cache/).
set -euo pipefail

src="$(cd "$(dirname "$0")/.." && pwd)"
build="$(realpath "${DVO_BUILD_ROOT:?Set DVO_BUILD_ROOT to the build environment}")"
mkdir -p "$src/target"
exec nice -n 12 bwrap --unshare-user --uid 0 --gid 0 \
    --ro-bind "$build/ubuntu" / --dev /dev --proc /proc --tmpfs /tmp \
    --bind "$build/cargo" /tmp/cargo --ro-bind "$build/rustup" /tmp/rustup \
    --ro-bind "$build/noble-cache" /tmp/dvo-cache \
    --ro-bind "$src" /src --bind "$src/target" /src/target \
    --ro-bind /etc/resolv.conf /etc/resolv.conf \
    --clearenv --setenv PATH /tmp/cargo/bin:/usr/bin:/bin \
    --setenv CARGO_HOME /tmp/cargo --setenv RUSTUP_HOME /tmp/rustup \
    --setenv CARGO_TARGET_DIR /src/target/noble --setenv CARGO_BUILD_JOBS 4 \
    --setenv APPIMAGE_EXTRACT_AND_RUN 1 --chdir /src -- "$@"
