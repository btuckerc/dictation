#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
umask 077
work=$(mktemp -d /private/tmp/native-entry.XXXXXXXX)
trap 'if [[ -n ${pid:-} ]]; then kill "$pid" 2>/dev/null || true; fi; rm -rf "$work"' EXIT
bash build.sh "$work/NativeEntry.app" "$work/client"
clang -Wall -Werror -O2 -fobjc-arc -DFIXTURE -framework Cocoa -framework InputMethodKit Entry.m -o "$work/server"
"${RUSTC:-/opt/homebrew/opt/rust/bin/rustc}" --edition 2021 -O harness.rs -o "$work/client"
cd "$work"
mkdir .dictation-native
./server "$work/.dictation-native" "$work/client" &
pid=$!
for ((i=0; i<100; i++)); do
    [[ -S .dictation-native/entry.sock ]] && break
    sleep .02
done
export HOME="$work" DICTATION_IMK_EXECUTABLE="$work/server"
cp client impostor
./impostor reject
chmod 755 .dictation-native
./client reject
chmod 700 .dictation-native
./client
