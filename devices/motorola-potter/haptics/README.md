# Potter touch feedback

This patch targets the **XT1687** running `linux-postmarketos-qcom-msm8953`
`7.1.3-r2` (source tag `v7.1.3-r0`). It checks the Potter machine, PMI8950
compatible string, register base, ERM actuator and direct playback mode.
The local APK installs the module in the kernel's `updates` directory.
It leaves the original kernel module and boot partition in place.

## Why duration alone had little effect

The [upstream driver](https://github.com/msm8953-mainline/linux/blob/v7.1.3-r0/drivers/input/misc/qcom-spmi-haptics.c#L769-L794)
converts a 16-bit rumble magnitude to eight bits and treats the result
as a percentage. Both levels previously used by the shell reached a
3.596 V setting on this phone. The [board definition](https://github.com/msm8953-mainline/linux/blob/v7.1.3-r0/arch/arm64/boot/dts/qcom/msm8953-motorola-potter.dts#L217-L225)
specifies 2.6 V. The unmodified module also writes a raw cycle count of
32 into a three-bit field, leaving its value zero.

The [Motorola kernel device tree](https://github.com/LineageOS/android_kernel_motorola_msm8953/blob/lineage-18.1/arch/arm/boot/dts/qcom/msm-pmi8950.dtsi)
specifies eight short-circuit debounce cycles. Its [QPnP driver](https://github.com/LineageOS/android_kernel_motorola_msm8953/blob/lineage-18.1/drivers/platform/msm/qpnp-haptic.c)
encodes this as `log2(8) - 2 = 1`. The local patch uses this setting,
scales across the full input range, caps the voltage at 15 steps of
116 mV and keeps the 400 mA limit. Register values indicate programmed
limits. They are not measurements at the motor.

The worker runs under a mutex. A short-circuit interrupt latches off
all further playback in the loaded driver, including work already queued.
The handler attempts both stop operations before acknowledging the
interrupt. A hardware status fault or communication error also stops
the driver. There is no automatic retry.

## Tests and inspection

The original module's interrupt count had reached 2,198. Under the
corrected module the count stayed there during monitored 40, 55 and
85 ms pulses and regular button use. After the next boot it was zero.
The phone's owner preferred Firm.

| Level | Buttons (ms) | Keys (ms) |
| --- | ---: | ---: |
| Light | 6 | 7 |
| Medium | 30 | 18 |
| Firm | 55 | 30 |
| Strong | 85 | 42 |

These commands only read the installed state.

```sh
modinfo -n qcom_spmi_haptics
cat /sys/module/qcom_spmi_haptics/version
cat /sys/module/qcom_spmi_haptics/parameters/faulted
grep haptics_sc_irq /proc/interrupts
```

Expected values are a path ending in `updates/qcom-spmi-haptics.ko`,
version `potter.1` and fault flag `N`. An APK signature covers the local
package. The kernel has no trusted module signing key for this separate
build and marks it out of tree and unsigned (`OE`). Signature enforcement
and the original module are unchanged.

For a persistent pause, create `/var/lib/cheip/haptics-off` as root and
restart the shell after saving your work. If the fault flag reads `Y`,
leave vibration paused and investigate the hardware. Repeated faults
may indicate a physical problem.

## Reproducing the host checks

Pass the unmodified source to the test. It verifies the source hash,
applies the patch in a temporary directory and compiles the actual worker,
playback and fault routines against a mock register bank.

```sh
python3 test_haptics.py /path/to/linux-7.1.3-r0/drivers/input/misc/qcom-spmi-haptics.c
```

The tests iterate all 65,536 strengths on each channel. They exercise
the stop path, closing with work pending, a short-circuit interrupt, a
hardware fault flag and simulated register failures. The local workspace
also has `potter-build/build-haptics.sh` for rebuilding the checked module
against the pinned postmarketOS kernel configuration.
