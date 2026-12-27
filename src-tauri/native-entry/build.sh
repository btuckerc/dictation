#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
out=${1:?absolute new app path}
peer=${2:?absolute canonical Dictation executable path}
[[ "$out" == /*.app && "$peer" == /* ]]
mkdir "$out"
mkdir -p "$out/Contents/MacOS"
mkdir "$out/Contents/Resources"
cp ../icons/icon.icns "$out/Contents/Resources/"
cp Info.plist "$out/Contents/"
plutil -insert DictationExecutable -string "$peer" "$out/Contents/Info.plist"
plutil -lint "$out/Contents/Info.plist"
clang -Wall -Werror -O2 -fobjc-arc -framework Cocoa -framework Carbon -framework InputMethodKit \
    Entry.m -o "$out/Contents/MacOS/NativeEntry"
