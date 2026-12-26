#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.local/opt/blood-0.0.23:$PATH" BLOOD_TOOLCHAIN=local
export CARGO_BUILD_JOBS=4 RAYON_NUM_THREADS=4
mkdir -p .local
work=$(mktemp -d "$PWD/.local/build.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
blood version
blood build --release --opt z --lto full -o "$work/blood-score"
strip "$work/blood-score"
mv "$work/blood-score" .local/blood-score
