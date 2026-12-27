# Linux and Windows release builds, run from scripts/build-cross.sh. Bullseye's glibc 2.31
# sets the oldest Linux the binaries run on (Ubuntu 20.04, Debian 11).
FROM rust:1-bullseye

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      gcc-x86-64-linux-gnu libc6-dev-amd64-cross \
      gcc-aarch64-linux-gnu libc6-dev-arm64-cross \
      gcc-mingw-w64-x86-64 \
      zip \
 && rm -rf /var/lib/apt/lists/*

# The bullseye image stopped updating at Debian 11's end of life; follow current stable.
RUN rustup update stable && rustup default stable && rustup target add \
      x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-pc-windows-gnu

ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
