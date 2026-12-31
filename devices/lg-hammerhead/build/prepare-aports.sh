#!/bin/sh
# Copy lg-hammerhead packages into a pmaports checkout for pmbootstrap.
#   prepare-aports.sh PMAPORTS CHEIP_OS_REPO
set -eu
APORTS="$1"
REPO="$2"
DEVDIR="$REPO/devices/lg-hammerhead"

rm -rf "$APORTS/device/testing/linux-postmarketos-qcom-msm8974"
mkdir -p "$APORTS/device/testing/linux-postmarketos-qcom-msm8974"
cp -r "$DEVDIR/kernel/." "$APORTS/device/testing/linux-postmarketos-qcom-msm8974/"

if [ -d "$DEVDIR/mesa" ]; then
	rm -rf "$APORTS/device/testing/mesa"
	mkdir -p "$APORTS/device/testing/mesa"
	cp -r "$DEVDIR/mesa/." "$APORTS/device/testing/mesa/"
fi
