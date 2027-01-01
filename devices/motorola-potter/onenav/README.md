# Moto G5 Plus Home button

The capacitive button below Potter's display supports four gestures.
Choose **Home button** under **Settings → Display & touch → System navigation**.
The gesture pill and the screen-edge Back gestures disappear. Choosing either
of the on-screen modes releases the button.

| Gesture | Linux key | Shell action |
| --- | --- | --- |
| Tap | 616 | Return to the launcher |
| Hold for 350 ms | 617 | Open Recents |
| Swipe left | 621 | Go back one step |
| Swipe right | 620 | Go back one step |

**Sound & vibration → Touch vibration** controls feedback and defaults to
on. Each accepted gesture gets one pulse at the selected **Touch strength**.
The [haptics fault guard](../haptics/README.md) still takes priority.

## Status

The driver is experimental. The initial standalone prototype failed to
start the firmware during a shell restart, followed by a GPU fault on
resume. The device needed a long Power press. That prototype has been
withdrawn. The current module requires the matching patched kernel. The
unmodified release kernel and the normal ROM build do not load it.

On an XT1687, a one-time RAM boot of the replacement kernel with
`potter.3` and an isolated Cheip profile delivered tap, hold, left and
right events from the physical sensor. The shell started detection on
unlock and released it on screen timeout. No GPU or haptics faults were
reported during those gestures. The test initramfs loaded DSP and wireless
drivers before their firmware was available. Keep them on the root
filesystem as in the original release.

The same phone subsequently started the updated shell and driver on a
normal reboot with a separate kernel and initramfs. Loading the original
91 early modules and keeping the other drivers on the root filesystem
restored Wi-Fi interface and sound card detection. The release kernel
and its own module directory remain in place for recovery.

The shell discovers the feature from input capabilities. It shows the
third option only if it can open the input and its control node. It
remembers the choice when a driver is temporarily missing. On disconnect
or a service error the shell restores the gesture pill. A pre-existing
`uinput-fpc` service providing all four OneNav keys is also supported.
Discrete hardware navigation keys retain their existing mode.

## Kernel and firmware

The current target is the XT1687 with a 4 KiB page size, kernel release
`7.1.3-msm8953-onenav1` and the postmarketOS msm8953 7.1.3-r2 configuration.
The [kernel patch](0001-potter-onenav-scm.patch) routes the limited
navigation requests through Linux's Qualcomm SCM driver. This shares the
firmware call lock, calling convention, memory allocator and busy handling
with other firmware clients. The driver holds a runtime power reference
on the Adreno device while making requests. It drops that reference and
releases the sensor clocks while waiting for a finger.

The [board wiring](https://github.com/LineageOS/android_kernel_motorola_msm8953/blob/lineage-18.1/arch/arm/boot/dts/qcom/msm8953-potter-fps.dtsi)
uses GPIO 63 for power, 28 for reset and 48 for interrupts. The module
enables the 4.8 MHz clock for SPI8. Firmware owns the SPI controller and
its reserved pins. Linux never maps the QSEE application region.

The phone's firmware loader provides `fpctzappfingerprint.mdt` and
`.b00` through `.b06` from the original modem filesystem. QSEE verifies
and starts the signed app. The module checks the service versions and
rejects a configured QSEECom client or an existing owner. It requests
only navigation configuration, start, poll and stop operations. There
is no interface for images, enrollment, matching or arbitrary commands.
No firmware is distributed here.

See the [downstream service definitions](https://github.com/LineageOS/android_kernel_motorola_msm8953/blob/lineage-18.1/include/soc/qcom/qseecomi.h)
and the [Motorola OneNav key layout](https://github.com/LineageOS/android_device_motorola_potter/blob/lineage-15.1/keylayout/uinput-fpc.kl).

## Input lifecycle

Registering the driver and probing the input device leave the sensor idle.
The shell must hold the `cheip-home-button` evdev device open and issue
`_IO('N', 8)` with a zero argument on `/dev/input/cheip-home-button-enable`.
Only one file can own the enable request. The kernel releases it when the
file closes, including after a shell crash. The driver stops before
suspend. The shell disarms it on lock, screen off, setup and protected
overlays. The button cannot wake or unlock the phone.

The [udev rules](99-cheip-potter-onenav.rules) give the input group
read access and keep the button out of the keyboard path. The optional
[OpenRC hook](potter-onenav.start) checks the board, kernel, all firmware
segments and the disable marker `/var/lib/cheip/onenav-off`. Neither the
hook nor the module is enabled in the stock image. For a temporary test,
load the driver manually only after the system is running.

To inspect a test system without starting the sensor, use these files.

```sh
grep -l -x cheip-home-button /sys/class/input/event*/device/name
cat /sys/module/potter_onenav/parameters/active
```

The flag reads `Y` during an active session. Choose **Gesture navigation**
and wait for `N` before unloading the module. The control descriptor keeps
the driver in use until the client releases it.

## Building for a local test

Use the msm8953-mainline `7.1.3-r0` source, postmarketOS 7.1.3-r2
configuration and matching Alpine LLVM toolchain. In a separate kernel
tree apply the SCM patch above and the [guarded haptics patch](../haptics/0001-potter-7.1.3.patch).
Build a full kernel and matching modules with `LOCALVERSION=-onenav1`.
The following commands assume a configured, in-tree kernel build with
the patches applied. Run them from this directory with `KDIR` set to
that tree.

```sh
python3 test_onenav.py
make -C "$KDIR" ARCH=arm64 LLVM=1 LOCALVERSION=-onenav1 Image.gz modules
make -C "$KDIR" ARCH=arm64 LLVM=1 LOCALVERSION=-onenav1 M="$PWD" W=1 modules
modinfo -F vermagic ./potter-onenav.ko
```

Check that the release and symbol versions match and use the same
kernel build to strip and sign the module. Keep all matching modules
together, including the guarded `potter.1` haptics driver. The original
kernel lacks the required `qcom_scm_potter_onenav` symbol.

## Verification

`test_onenav.py` runs the actual contact filter, activation gate, runtime
power handling, configuration, event loop and cleanup with mock hardware.
It also checks the boot hook against simulated firmware and kernel paths.
The shell tests cover mode selection, navigation, overlays, haptics and
fallback. An ARM64 VM exercised the real Linux input and control files,
the shell and Slint UI, repeated lock cycles and a simulated firmware
failure. A test motor recorded one FF_RUMBLE event per gesture with
6, 30, 55 and 85 ms durations at the respective strengths. It recorded
none with touch vibration disabled or the fault guard active.
The VM tests used synthetic contacts. Keep activation opt-in. On hardware,
confirm that both directions go back one page and that turning off touch
vibration keeps all four gestures working silently. Check the lock screen,
the launcher, an open app and the return to gesture navigation.
