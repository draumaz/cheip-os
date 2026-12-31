#!/bin/sh
# Build lk2nd-msm8974 for Google Nexus 5 (lg-hammerhead).
# Needs an arm-none-eabi toolchain. Hammerhead requires LK2ND_QCDTBS="".
set -eu
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
OUT="${1:-$HERE/out}"
LK2ND_DIR="${LK2ND_DIR:-$HERE/lk2nd-src}"

if [ ! -d "$LK2ND_DIR/.git" ]; then
	git clone --depth 1 https://github.com/msm8916-mainline/lk2nd.git "$LK2ND_DIR"
fi

make -C "$LK2ND_DIR" -j"$(nproc)" TOOLCHAIN_PREFIX=arm-none-eabi- \
	LK2ND_QCDTBS="" LK2ND_RAMOOPS_DEFAULT="always" lk2nd-msm8974

mkdir -p "$OUT"
cp "$LK2ND_DIR/build-lk2nd-msm8974/lk2nd.img" "$OUT/lk2nd-lg-hammerhead.img"
echo "Built $OUT/lk2nd-lg-hammerhead.img"
