#!/bin/sh
# Build lk2nd-msm8953 for Motorola Moto G5 Plus (motorola-potter).
# Needs arm-none-eabi-gcc, make, and dtc (device-tree-compiler).
set -eu
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
OUT="${1:-$HERE/out}"
LK2ND_DIR="${LK2ND_DIR:-$HERE/lk2nd-src}"

if [ ! -d "$LK2ND_DIR/.git" ]; then
	git clone --depth 1 https://github.com/msm8916-mainline/lk2nd.git "$LK2ND_DIR"
fi

if [ -d "$HERE/lk2nd" ]; then
	for p in "$HERE"/lk2nd/*.patch; do
		[ -f "$p" ] || continue
		git -C "$LK2ND_DIR" apply --check "$p" 2>/dev/null && git -C "$LK2ND_DIR" apply "$p"
	done
fi

make -C "$LK2ND_DIR" -j"$(nproc)" TOOLCHAIN_PREFIX="${TOOLCHAIN_PREFIX:-arm-none-eabi-}" \
	lk2nd-msm8953

mkdir -p "$OUT"
cp "$LK2ND_DIR/build-lk2nd-msm8953/lk2nd.img" "$OUT/lk2nd-motorola-potter.img"
echo "Built $OUT/lk2nd-motorola-potter.img"
