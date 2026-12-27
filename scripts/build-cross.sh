#!/usr/bin/env bash
# Builds the Linux (x86-64, ARM64) and Windows (x64) release archives into target/dist,
# inside a container so the host needs only Docker. Works on either host architecture:
# every target is cross-linked with its own gcc.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
dist="$root/target/dist"
image=strange-attractors-cross
targets=(x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-pc-windows-gnu)

docker build -t "$image" packaging/cross
# A separate target dir: the container's build scripts are Linux binaries.
docker run --rm \
  -v "$root":/src -w /src \
  -v strange-attractors-cargo-registry:/usr/local/cargo/registry \
  -e CARGO_TARGET_DIR=/src/target/cross \
  "$image" \
  sh -c "for t in ${targets[*]}; do cargo build --release --locked --target \$t || exit 1; done"

mkdir -p "$dist"
for target in "${targets[@]}"; do
  name="strange-attractors-$version-$target"
  stage="$dist/$name"
  rm -rf "$stage"
  mkdir -p "$stage"
  cp README.md LICENSE "$stage/"
  case "$target" in
    *windows*)
      cp "$root/target/cross/$target/release/strange-attractors.exe" "$stage/"
      rm -f "$stage.zip"
      docker run --rm -v "$dist":/dist -w /dist "$image" zip -qr "$name.zip" "$name"
      echo "$stage.zip"
      ;;
    *)
      cp "$root/target/cross/$target/release/strange-attractors" "$stage/"
      tar -C "$dist" -czf "$stage.tar.gz" "$name"
      echo "$stage.tar.gz"
      ;;
  esac
  rm -rf "$stage"
done
