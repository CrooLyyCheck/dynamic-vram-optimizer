#!/usr/bin/env bash
# Private PID namespace and /dev keep live games and the real GPU out of fixtures.
set -euo pipefail
cd "$(dirname "$0")"
exec nice -n 12 bwrap --dev-bind / / --unshare-pid --proc /proc --dev /dev \
    bash fixture.sh "$@"
