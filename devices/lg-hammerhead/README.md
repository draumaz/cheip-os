# Google Nexus 5 (`lg-hammerhead`)

> **Work in progress.** Cheip OS boots to the home and the shell is drawn
> on the GPU. A patched `linux-postmarketos-qcom-msm8974` kernel (6.16.12)
> with Krait cpufreq, L2 SAW voltage scaling, L2 cache scaling, GPU SMMU
> + A3xx fixes, MPM/CPU power collapse, Venus video decoding, and WCD9320
> Taiko audio is now included in this folder and queued for on-device
> testing on the Nexus 5.

<p align="center">
  <img src="photos/welcome.jpg" width="24%" alt="First start on the Nexus 5">
  <img src="photos/home.jpg" width="24%" alt="Home on the Nexus 5">
  <img src="photos/lock.jpg" width="24%" alt="Lock screen on the Nexus 5">
  <img src="photos/about.jpg" width="24%" alt="About phone: LG Nexus 5, Cheip OS 0.6.34, kernel 6.16.12">
</p>

LG D820/D821: MSM8974 (Snapdragon 800, four Krait 400 cores up to
2.26 GHz), 2 GB RAM, Adreno 330, 1080×1920 IPS, BCM4339 Wi-Fi, WCD9320
(Taiko) audio codec. Kernel: `linux-postmarketos-qcom-msm8974` (6.16.12)
with the patches in [`kernel/`](kernel/).

## Install

Cheip OS runs from the internal memory (userdata). Android is gone after
this; back up the phone first. Steps in [`install.json`](install.json).
The short form:

1. Unlocked bootloader and TWRP.
2. In TWRP, write `lk2nd-lg-hammerhead.img` (`lk2nd-msm8974` built with
   `LK2ND_QCDTBS=""` and `LK2ND_RAMOOPS_DEFAULT="always"`) to the `boot`
   partition.
3. In TWRP, write the Cheip OS image (`lg-hammerhead.img`) to `userdata`.
4. Power off and start the phone. lk2nd starts the kernel from the image.

**Use lk2nd.** With the kernel written straight to `boot` (the usual
fastboot way) the phone stopped at the Google logo on most boots, before
USB came up, with the very same files that sometimes booted fine.

## What's here

- [`device.json`](device.json): status and what works.
- [`kernel/`](kernel/): patched `linux-postmarketos-qcom-msm8974` 6.16.12
  with `hammerhead.config` and 44 numbered patches:
  - Krait cpufreq + thermal throttling + L2 SAW voltage regulator
    (`900-1100 mV`) + L2 cache clock scaling, using exact Nexus 5
    `speed0`/`speed1`/`speed2` PVS `0..6` voltage tables from downstream
    `arch/arm/mach-msm/acpuclock-8974.c` (up to `2265.6 MHz` on speed1).
  - Adreno 330 behind `arm-smmu` (with downstream `kgsl_iommu` BFB
    registers), 128 MB VRAM carveout, MDP5/A3xx stability fixes, and
    Venus video decoding support.
  - Qualcomm MPM wakeup controller, CPU hotplug power collapse, and
    `pstore`/`ramoops` crash log support.
  - Polled `tsens` (drops the level-triggered IRQ to avoid interrupt
    storms when warm).
  - Audio: ADSP/APR (`q6core`, `q6afe`, `q6asm` `MultiMedia1`/`MultiMedia2`,
    `q6adm`), LPASS SLIMbus NGD, PM8941 `DIV_CLK1` MCLK (`gpio15`),
    WCD9320 (Taiko) codec (`reset-gpios = <&tlmm 63>`), `msm8974` QDSP6
    machine driver (`model = "Nexus5"`, `hp-det-gpios = <&tlmm 65>`),
    lineout and earpiece class-H PA/DAC support, and freezable jack poll
    workqueue for suspend.
- [`mesa/`](mesa/): Mesa 26.3.3 with two Adreno A3xx freedreno fixes
  (`freedreno-a3xx-end-direct-loads` for GTK4/GL hangs and
  `freedreno-a3xx-split-instanced-draws` for missing glyphs in Firefox).
- [`pkg/`](pkg/): the `cheip-device-lg-hammerhead` package, installed next
  to `postmarketos-ui-cheip` (pulls in `alsa-utils`, `modemmanager`, and
  `modemmanager-openrc`):
  - `60-cheip-hammerhead.conf` (kernel command line):
    `module_blacklist=simpledrm cpuidle.off=1`. `postmarketos-ui-cheip`
    puts simpledrm in the initramfs for the Lumia's UEFI framebuffer;
    loaded early here it hung the boot before USB and display.
    `cpuidle.off=1` avoids occasional Krait `cpu-spc` core freezes seen
    on MSM8974.
  - `shell.env`: `SLINT_BACKEND=linuxkms-skia-opengl` and
    `CHEIP_RENDERER=gpu`, as on the Galaxy S4.
  - `brcmfmac-hammerhead.conf`, `50-hammerhead-wifi.conf`: BCM4339 Wi-Fi
    settings for the 2013-era Broadcom firmware.
  - `hammerhead-backlight.start`: turns the panel backlight on once
    after the shell starts.
  - `60-hammerhead-sound.conf`, `hammerhead-sound.start`,
    `hammerhead-jack-watch`: ALSA `dmix`/`softvol`/`dsnoop` on card
    `Nexus5`, speaker and handset mic (`AMIC1`/`ADC1` -> `DEC7` ->
    `SLIM TX7`) initialization, and automatic speaker/headphone switching
    on `Headphone Jack` input events.
  - `cheip-sleep`: `s2idle` suspend helper for Cheip OS automatic sleep.
  - `cheip-device-lg-hammerhead.post-install`: sets the Cheip boot logo at
    install time and skips the first-boot reboot of `cheip-bootfix`.
- [`build.sh`](build.sh): builds `lk2nd-lg-hammerhead.img` with
  `LK2ND_QCDTBS=""` and `LK2ND_RAMOOPS_DEFAULT="always"`.
- [`build/prepare-aports.sh`](build/prepare-aports.sh): copies `kernel/`
  and `mesa/` into a pmaports checkout for `pmbootstrap`.

## Status

Verified on a D821 (12/2026), Cheip OS 0.6.34 (stock pmaports kernel):

- **Works**: display (72 Hz), touch, GPU (freedreno, Skia GL), Wi-Fi,
  Bluetooth, battery and charging, USB networking and SSH, power and
  volume keys, sensors (light, proximity, accelerometer, gyroscope,
  compass, barometer).

Implemented and queued for Nexus 5 hardware testing (Cheip OS 0.6.48 +
patched kernel):

- **cpufreq**: Krait frequency scaling (300 MHz – 2.26 GHz), L2 SAW
  regulator, L2 cache clock scaling, thermal throttling.
- **Audio**: WCD9320 (Taiko) over SLIMbus/QDSP6 (`Nexus5` card), speaker
  (`RX7` -> `SPK_OUT`), earpiece (`DAC1` -> `EAR`), wired headphones
  with automatic jack switching (`gpio65`), main handset mic (`AMIC1`).
- **GPU stability**: Adreno 330 `arm-smmu` with downstream BFB table,
  128 MB VRAM carveout, A3xx freedreno Mesa patches.
- **Suspend**: `s2idle` via `cheip-sleep`.
- **Modem**: `modemmanager`/`modemmanager-openrc` added to device package
  dependencies (kernel already enables `QCOM_Q6V5_MSS`, `QRTR_SMD`,
  `QCOM_BAM_DMUX`, `WWAN`).
- **Android apps**: Waydroid kernel options verified enabled
  (`ANDROID_BINDER_IPC`, `PSI`, `MEMFD_CREATE`, `OVERLAY_FS`, `SQUASHFS`,
  `FUSE_FS`, `VETH`, `BRIDGE`); Aurora Store install hang still needs
  re-testing with cpufreq and GPU fixes.

Still missing:

- Camera.

Notes:

- `cheip-report` has since been updated upstream to detect any online USB
  power supply (not just `smbb-usbin`).
- `cheip-bootfix` reboots once whenever it rewrites `extlinux.conf`; a
  warm reboot from this kernel could leave the phone at the Google logo
  before lk2nd was in use.

## Credits

MSM8974 kernel patches adapted from
[`samsung-mondrianwifi`](../samsung-mondrianwifi) (koenieee),
[MahanHD/postmarketos-amami](https://github.com/MahanHD/postmarketos-amami),
[RobLymm/xperia-sirius-linux](https://github.com/RobLymm/xperia-sirius-linux),
and z3ntu's WCD9320 driver. Nexus 5 voltage tables and hardware wiring
from `LineageOS/android_kernel_lge_hammerhead`.
