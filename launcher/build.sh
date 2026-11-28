#!/usr/bin/env bash
# Builds Project Neptune VI, the player's launcher, on Linux.
#   ./build.sh            a quick build that needs .NET 8 installed
#   ./build.sh --release  Native AOT, one native executable (needs clang and zlib headers)
set -euo pipefail
cd -- "$(dirname -- "$0")"
release=0
for a in "$@"; do
    case "$a" in
        --release) release=1 ;;
        *) printf 'Usage: %s [--release]\n' "$0" >&2; exit 2 ;;
    esac
done
case "$(uname -m)" in
    x86_64) rid=linux-x64 ;;
    aarch64) rid=linux-arm64 ;;
    *) printf 'Unsupported Linux architecture: %s\n' "$(uname -m)" >&2; exit 1 ;;
esac
name=ProjectNeptuneVI
if [[ $release == 0 ]]; then
    output="dist/$name-$rid"
    dotnet publish Neptune.csproj -c Release -r "$rid" --self-contained false -p:PublishAot=false -o "$output"
    printf 'Launch with ./%s/%s\n' "$output" "$name"
else
    output="dist/$name-$rid-native"
    dotnet publish Neptune.csproj -c Release -r "$rid" -o "$output"
    tar -czf "dist/$name-$rid.tar.gz" -C "$output" .
    printf 'Built dist/%s-%s.tar.gz\n' "$name" "$rid"
fi
