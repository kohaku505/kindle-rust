#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
SYSROOT=$(rustc --print sysroot)
HOST=$(rustc -vV | sed -n 's/^host: //p')
LLD="$SYSROOT/lib/rustlib/$HOST/bin/rust-lld"
if [ ! -x "$LLD" ]; then
    LLD=$(find "$SYSROOT" -type f -name rust-lld | head -n 1)
fi
if [ -z "${LLD:-}" ]; then
    echo "rust-lld not found under $SYSROOT" >&2
    exit 1
fi

export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER="$LLD"
export RUST_FONTCONFIG_DLOPEN=1
export RUSTFLAGS="-L native=$ROOT/rust/musl-stubs"

for crate in oasis-launcher oasis-reader; do
    name=${crate#oasis-}
    echo "==> building $crate"
    CARGO_TARGET_DIR="${TARGET_ROOT:-$ROOT/target}/$name" cargo build --release \
        --manifest-path "$ROOT/rust/$crate/Cargo.toml" \
        --target armv7-unknown-linux-musleabihf "$@"
done
