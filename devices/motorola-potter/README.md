# Motorola Moto G5 Plus (`motorola-potter`)

Cheip OS 0.6.48 boots on the XT1687 with the Tianma panel. The test
phone ran the community postmarketOS `qcom-msm8953` target with
`linux-postmarketos-qcom-msm8953` 7.1.3-r2 and its existing
`lk2nd` 23.1-r1-postmarketos. See [Hardware tests](#hardware-tests)
for the scope of verification.

## Hardware

- **SoC**: Qualcomm Snapdragon 625 (MSM8953, 8× Cortex-A53, `aarch64`)
- **GPU**: Adreno 506 (Freedreno A5xx, `a506_zap` from `firmware-qcom-msm8953`)
- **Display**: 5.2" 1080×1920 IPS LCD (`3x` UI scale = 360×640 logical points)
  - Two known factory panel variants selected by `lk2nd`:
    - Tianma (`tianma,tl052vdxp02`)
    - BOE (`boe,bs052fhm-a00-6c01`)
  - Backlight: `pmi8950_wled` (`CONFIG_BACKLIGHT_QCOM_WLED=y`)
- **Touchscreen**: Synaptics RMI4 over I2C (`&i2c_3` at `0x20`, reset GPIO 64, IRQ GPIO 65, `pm8953_l22` + `pm8953_l6`)
- **Crash logs**: `ramoops@ef000000` (512 KiB) with `CONFIG_PSTORE_RAM=y`

## Building the ROM locally

`build.sh` builds only the lk2nd bootloader. For the userdata image, use
pmbootstrap with device `qcom-msm8953`, UI `cheip`, and the additional
package `cheip-device-motorola-potter`.

If `cheip-shell` fails with `cannot execute 'cc1'` under `crossdirect`,
use pmbootstrap's global `--no-cross` option before `build`. With the
Cheip packages staged and checksummed in pmaports, run this command.

```sh
pmbootstrap --no-cross build --arch aarch64 \
    cheip-shell postmarketos-ui-cheip cheip-device-motorola-potter
```

This uses the target compiler under QEMU for `cheip-gpuflip`. Include
`prebuilt/cheip-shell-aarch64` in the shell source archive to avoid compiling
the Rust shell under emulation. Install with `--add cheip-device-motorola-potter`
and copy the exported `qcom-msm8953.img` symlink's contents to
`motorola-potter.img` with `cp -L`.

For the scaled FemtoVG renderer, build the local shell with the AArch64
sysroot described in `scripts/cross-sysroot.sh`. From the repository root,
set `SYSROOT` to its path and run the following before packaging.

```sh
mkdir -p prebuilt
CHEIP_ARCH=aarch64 CHEIP_FEATURES=device sh scripts/cross-shell.sh \
    "$SYSROOT" prebuilt/cheip-shell-aarch64 strip
```

Include the modified shell sources and this executable in the Cheip source
archive. The upstream binary lacks the render-width setting. A local build
without Telegram app credentials uses Novagram's manual API key entry.

For vibration, include the [Potter haptics update](haptics/README.md)
for the matching kernel. The shell pauses vibration if the update is absent.
For physical Home button navigation, include the [OneNav module, udev
rule and startup hook](onenav/README.md) with the updated shell. OneNav
requires the patched kernel and its complete set of matching modules.
An unmodified release kernel can run the haptics update alone.

## Install (internal `userdata`)

**Back up internal storage first.** Flashing erases all of `userdata`,
including an existing postmarketOS installation there. Leave `aboot`,
`sbl1`, `rpm`, `tz`, `modem`, `fsg`, `persist` and `dsp` untouched.
Use `fastboot devices` to identify the phone. If several devices are
attached, add `-s SERIAL` to each command.

1. Unlock the bootloader and charge the battery to at least 50%.
2. Enter Motorola fastboot (Volume Down + Power) and connect over USB.
3. Keep an existing, working Potter `lk2nd`. If needed, install it from
   Motorola fastboot with `fastboot flash boot lk2nd-motorola-potter.img`.
4. Reboot while holding Volume Down to enter **lk2nd fastboot**.
   ```sh
   fastboot reboot
   ```
5. Check the lk2nd screen and flash Cheip OS to `userdata`.
   ```sh
   fastboot -S 128M flash userdata motorola-potter.img
   fastboot reboot
   ```

Allow time for filesystem expansion on first boot. Change the local build's
initial password (`cheip` / `147147`) with `passwd` after signing in.

To revert: boot into Motorola fastboot (Volume Down + Power) and flash
stock Motorola firmware or a custom recovery and ROM.

## USB Debugging

During bringup, `cheip-device-motorola-potter` configures OpenSSH strictly
on the USB gadget network (`ListenAddress 172.16.42.1`, never exposed on
Wi-Fi) and keeps `cheip-remote` disabled (`/var/lib/cheip/remote-off`):

```sh
ssh cheip@172.16.42.1
```

Key bringup logs:
- `/var/log/cheip-potter-bringup.txt` (DT, DRM, backlight, I2C `0x20`, input, `dmesg` snapshot)
- `/var/log/cheip-shell.log` (Cheip OS shell output)
- `/sys/fs/pstore/` (previous kernel crash logs, if any)

## What's here

- [`device.json`](device.json): port metadata and verified feature status.
- [`install.json`](install.json): fastboot + `lk2nd` install steps.
- [`build.sh`](build.sh): builds `lk2nd-msm8953` (`lk2nd-motorola-potter.img`), applying any optional patches from `lk2nd/*.patch`.
- [`haptics/`](haptics/README.md) contains the local driver patch and host tests.
- [`onenav/`](onenav/README.md) contains the Home button driver and gesture tests.
- [`pkg/`](pkg/): `cheip-device-motorola-potter` package:
  - `shell.env` selects FemtoVG, scales the UI and provides software fallback.
  - `10-cheip-usb-ssh.conf` and `potter-usb-ssh.start`: USB-only `sshd` on `172.16.42.1`.
  - `potter-bringup.start`: logs display/touch/DRM diagnostics, retries `rmi4_i2c` bind on `*-0020` (upstream `cheip-shell.initd` only retries `*-004b`), and guards against dark WLED backlight (`brightness == 0`).
  - `60-cheip-potter.conf`: adds `lk2nd.pass-ramoops` to kernel cmdline.
  - `cheip-device-motorola-potter.post-install` / `.post-upgrade`: sets Plymouth `Theme=cheip`, touches `/var/lib/cheip/bootfix-rebooted`, enables OpenRC services, removes Lumia-only `cheip-firmware`, disables `tty1` getty.
- [`test_offline.py`](test_offline.py): host-side checks for metadata, APKBUILD, script syntax, and `shell.env` fallback logic.

## Hardware Tests

- An XT1687 with the Tianma panel booted from internal storage and
  completed setup. The first boot attempt shut down. Booting the same
  kernel and initramfs once from RAM enabled first-boot expansion. A
  subsequent restart used the installed lk2nd. On the latest restart,
  USB went away and the screen stayed black until a long Power press.
  The previous log stopped at filesystem unmounts with no saved crash
  report. The boot partition still matched its original SHA-256 checksum.
  If a restart stalls like this, hold Power until the phone restarts, then
  release it. See the [Moto G5 Plus user guide, page 55](https://www.consumercellular.com/assets/documents/Manuals/Moto%20G5%20Plus%20User%20Guide.pdf#page=55).
- The 1080×1920 panel runs at 60 Hz. The Synaptics s3203b on I²C address
  `0x20` reported touches. DRM delivered page flips with FemtoVG on the
  Adreno 506. Skia OpenGL stalled before the first frame on this unit.
- USB networking and SSH worked. Battery readings increased on USB.
  The BOE panel, wireless connectivity, audio, sensors, modem, camera and
  suspend still need validation.

### Home button navigation

Open **Settings → Display & touch → System navigation → Home button**.
Tap the button below the display to return Home, hold it for Recents, or
swipe across it in either direction to go Back. This mode removes the
navigation pill and the screen-edge Back gestures. The original gesture
and three-button modes remain available.

**Sound & vibration → Touch vibration** is on by default and controls all
four gestures. The button uses the same **Touch strength** as the rest of
the interface and stays inactive while locked or asleep.

The [experimental OneNav driver](onenav/README.md) needs a matching
patched kernel. On the XT1687, all four physical gesture types reached
the input driver. A subsequent normal boot loaded the separate kernel,
button module and shell listener with the original user profile.

The stock ROM keeps its two on-screen modes. The third option appears
when a compatible button is available. If it disconnects, gestures
return until the button is available again.

### Touch feedback

Open **Settings → Sound & vibration → Touch strength**. Potter starts
at **Firm**. Choose Light, Medium, Firm or Strong to preview and save the
level. Button and keyboard vibration have separate switches. Key presses
use shorter pulses. These settings leave notification timing unchanged.

The stock module reported repeated short-circuit interrupts on the XT1687.
The local build uses a voltage cap of 1.74 V with the existing 400 mA
current limit. The first short-circuit interrupt latches the driver off.
See [driver notes and checks](haptics/README.md) for the test results and
the manual pause option.

### Renderer settings

The local FemtoVG build draws at **720×1280** by default and uses GLES to
scale to the panel's 1080×1920 mode. The default layout is 360×640.
The tradeoff is slightly softer edges. On the XT1687, two continuous home
page drags on the installed release averaged 59.1 and 59.6 fps. Earlier
native-resolution runs averaged 31.0 fps. The cold Settings launch
averaged 52.1 fps and two warm launches averaged 56.8 and 56.9 fps.
These are DRM page flips during motion. They exclude
the delay before the first flip and do not predict every app's frame rate.

While an app grows from its icon, the home page fades into the wallpaper's
existing blur. The icons return as the app shrinks. Recents can take a
half-size preview directly from the last full app frame on the scaled GPU
surface. Rotation, screen filters and unsupported renderers use the normal
snapshot path.

Recents reuses cards and stops drawing the launcher when its wallpaper
is covered. On the XT1687, the r8 build improved scrolling through four
cards from 43.7 to 59.8 fps. The transition after releasing an upward
swipe averaged 59.8 fps across 14 repeat entries, up from 46.1 fps.

When a full-screen app shrinks into Recents, the shell draws the switcher
behind it from the first frame. The preview still fits when Small or Large
display sizes produce fractional dimensions. On scaled FemtoVG, a Home
hold can also raise the UI thread's minimum CPU utilization request for
150 ms. This hint is optional and skipped during a drag or in Battery Saver.

At 720×1280 with Small display size, seven fresh shell sessions per build
replayed the Home hold event from Calculator through the Home button input
device. During the first 340 ms after that event, the display averaged
53.3 fps on r8 and 59.9 fps on r10. The longest interval between flips
fell from 83.6 to 18.3 ms. The longest wait for the first flip fell from
150 to 96 ms. Repeat entries and opens from the launcher can still drop
frames.

Set `/var/lib/cheip/render-width` to
`1080` for native rendering, or use `900`, `720`, `540`, `450` or `360`.
Remove the file to restore the default. Restart the shell for changes to
take effect. Save your work first.

A missing render node, `/var/lib/cheip/gpu-ui-off` or three consecutive
early exits selects the CPU. The CPU path uses `SLINT_DRM_FLIP=1` to keep
partially drawn frames off the screen. After two early exits the shell
first tries native-resolution FemtoVG. Skia OpenGL is opt-in only on
binaries that include it.
