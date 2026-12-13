# Canonical task entrypoint for AI coding agents

default:
  @just --list

fmt:
  cargo fmt --all

check:
  cargo fmt --check
  cargo clippy --all-targets --all-features -- -D warnings

test:
  cargo nextest run || cargo test
  @if [ -f src/lib.rs ] || grep -qE '^\[workspace\]|^\[lib\]' Cargo.toml; then cargo test --doc; fi

cov:
  cargo llvm-cov --all-features --workspace

audit:
  cargo deny check
  cargo audit
  cargo machete

# Universal macOS .app, zipped into target/dist
bundle-macos:
  ./scripts/bundle-macos.sh

# Linux (x86-64, ARM64) and Windows (x64) archives into target/dist; needs Docker
build-cross:
  ./scripts/build-cross.sh
