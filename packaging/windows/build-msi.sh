#!/bin/sh
# Construit l'installeur Windows (MSI) depuis Linux.
# Prérequis : cible rustup x86_64-pc-windows-gnu, MinGW-w64 (gcc, windres),
# msitools (wixl).
# Sortie : target/wix/lightmeter-<version>-x86_64.msi
set -eu
cd "$(dirname "$0")/../.."

target=x86_64-pc-windows-gnu
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
out=target/wix/lightmeter-$version-x86_64.msi

cargo build --release --locked --target "$target"
mkdir -p target/wix
wixl --arch x64 \
    -D Version="$version" \
    -D Exe="target/$target/release/lightmeter.exe" \
    -D Root=. \
    -o "$out" \
    packaging/windows/lightmeter.wxs
echo "$out"
