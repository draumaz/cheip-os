# Motorola Moto G5 Plus (`motorola-potter`)

> **Port in progress (initial bringup).** First ROM image scaffolded on top
> of the generic community postmarketOS `qcom-msm8953` target
> (`linux-postmarketos-qcom-msm8953` v7.1.3-r0) and `lk2nd-msm8953`.
> Awaiting live hardware testing on the device; priority is reliable boot
> to the Cheip OS home screen with functioning touch.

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

## Install (internal `userdata`)

**Back up your data first.** This replaces Android on `userdata`.
Write **only** to `boot` and `userdata` — never write to `aboot`, `sbl1`,
`rpm`, `tz`, `modem`, `fsg`, `persist`, or `dsp`.

1. Unlock the bootloader and charge the battery to at least 50%.
2. Enter Motorola fastboot (Volume Down + Power) and connect over USB.
3. Flash `lk2nd`:
   ```sh
   fastboot flash boot lk2nd-motorola-potter.img
   fastboot reboot   # hold Volume Down to enter lk2nd fastboot
   ```
4. Flash Cheip OS to `userdata`:
   ```sh
   fastboot flash userdata motorola-potter.img
   fastboot reboot
   ```

First boot default password: `147147` (user `cheip`).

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
- [`pkg/`](pkg/): `cheip-device-motorola-potter` package:
  - `shell.env`: 3-tier Slint backend selection (`linuxkms-skia-opengl` → `linuxkms-femtovg` → `linuxkms-software`), `CHEIP_RENDERER=gpu`, `FD_MESA_DEBUG=inorder`, `GSK_RENDERER=cairo`, `SLINT_SCALE_FACTOR=3`.
  - `10-cheip-usb-ssh.conf` and `potter-usb-ssh.start`: USB-only `sshd` on `172.16.42.1`.
  - `potter-bringup.start`: logs display/touch/DRM diagnostics, retries `rmi4_i2c` bind on `*-0020` (upstream `cheip-shell.initd` only retries `*-004b`), and guards against dark WLED backlight (`brightness == 0`).
  - `60-cheip-potter.conf`: adds `lk2nd.pass-ramoops` to kernel cmdline.
  - `cheip-device-motorola-potter.post-install` / `.post-upgrade`: sets Plymouth `Theme=cheip`, touches `/var/lib/cheip/bootfix-rebooted`, enables OpenRC services, removes Lumia-only `cheip-firmware`, disables `tty1` getty.
- [`test_offline.py`](test_offline.py): host-side checks for metadata, APKBUILD, script syntax, and `shell.env` fallback logic.

## Hardware Tests

Pending first live bringup on physical hardware.
