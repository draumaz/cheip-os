# Google Nexus 5 (`lg-hammerhead`)

> **Port in progress.** Cheip OS 0.6.48 boots on the D820 with lk2nd
> and the patched MSM8974 kernel. See [hardware tests](#hardware-tests)
> for measured results and remaining gaps.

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

The D820 test used the stock unlocked HHZ11d bootloader with lk2nd
in `boot` and four sparse pieces of the OS image in `userdata`.
HHZ11d rejected FILL chunks. The working files used 4096-byte blocks
and only RAW and DONT_CARE chunks, split at blocks 114688, 229376 and
344064. Each file describes offsets from the start of the same image.
This method leaves recovery alone. To reproduce the pieces from
the raw image, use a new output directory and run from the repo root.

```sh
python3 devices/lg-hammerhead/build/split-sparse.py lg-hammerhead.img sparse
```

The script only creates files. It reproduced all four D820 test pieces
byte for byte. Use every part in numerical order from the same build.

## What's here

- [`device.json`](device.json): status and what works.
- [`kernel/`](kernel/): patched `linux-postmarketos-qcom-msm8974` 6.16.12
  with `hammerhead.config` and 46 numbered patches:
  - Krait cpufreq + thermal throttling + L2 SAW voltage regulator
    (`900-1100 mV`) + L2 cache clock scaling, using exact Nexus 5
    `speed0`/`speed1`/`speed2` PVS `0..6` voltage tables from downstream
    `arch/arm/mach-msm/acpuclock-8974.c` (up to `2265.6 MHz` on speed1).
  - Adreno 330 behind `arm-smmu` (with downstream `kgsl_iommu` BFB
    registers), 128 MB default VRAM carveout (192 MB on the tested image),
    MDP5/A3xx stability fixes and Venus video decoding support.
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
  - `/usr/share/cheip/keep-msm-vram` preserves the stock device's
    `msm.vram=192m` argument. The MSM driver is built in. For an existing
    installation where the argument is gone, restore it to the
    `append` line of `/boot/extlinux/extlinux.conf` before rebooting.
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
  - `cheip-sleep` installs as `hammerhead-sleep-test` for manual testing
    only. The automatic sleep entry point is deliberately absent.
  - The install hook sets the Cheip boot logo and skips the first
    `cheip-bootfix` reboot. Install and upgrade hooks set the OpenRC
    order for ModemManager when there is no local configuration.
- [`build.sh`](build.sh): builds `lk2nd-lg-hammerhead.img` with
  `LK2ND_QCDTBS=""` and `LK2ND_RAMOOPS_DEFAULT="always"`.
- [`build/prepare-aports.sh`](build/prepare-aports.sh): copies `kernel/`
  and `mesa/` into a pmaports checkout for `pmbootstrap`.

## Hardware tests

The D820 (16 GB, rev 11, HHZ11d) ran an unofficial Cheip OS 0.6.48
build from `7faebd8` with kernel `6.16.12 #21-postmarketos-qcom-msm8974`,
Mesa 26.3.3 and device package 0.4-r0. Tests started 31 December 2026.
Fixes tested over SSH are identified separately below. This is a port,
and the test does not qualify an official OTA for stable distribution.

| Area | D820 result |
| --- | --- |
| Boot | Three consecutive warm reboots reached the GPU shell through lk2nd. Each had a new boot ID. USB SSH returned after 55, 56 and 56 seconds, and Wi-Fi reconnected on all three. |
| Display and input | DRM reported an active 1080×1920 mode at 72 Hz. The owner completed setup and confirmed touch, rotation and the home screen. The shell logged Skia OpenGL. |
| Networking | USB networking and SSH worked. Wi-Fi associated and downloaded over HTTPS. Bluetooth discovery returned 83 device events in 10 seconds. Pairing and Bluetooth audio are untested. |
| Sound and vibration | The owner heard distinct speaker and earpiece tones and felt the PWM vibrator. Earpiece routing was selected manually in ALSA. A 960 Hz tone was detected in both handset and secondary mic capture. Speech quality and calls are untested. |
| Android | Cheip's helper verified and installed the ARM LineageOS 20 images. First boot took about 54 seconds. SurfaceFlinger reported freedreno FD330 and OpenGL ES 3.0. Installing the catalog APK for Aurora Store 4.8.6 with `waydroid app install` took about two seconds. Android listed version code 78 and Waydroid created the desktop entry. Android reported the first activity displayed in 1.9 seconds and 34 frames rendered. The Cheip Store install button and account sign-in were not tested. |
| Motion and environment | Read accelerometer, gyro, compass, pressure, light and proximity values via IIO. The separate Qualcomm sensor service timed out. |
| CPU and heat | All four cores reached 2265.6 MHz with schedutil. There are 26 frequencies starting at 300 MHz. Throttling began near 75 °C. After about four minutes under four-core load the hottest sampled core was 84 °C. The phone stayed responsive and cooled after the load stopped. |
| Power | MAX17048 capacity and voltage were readable. The BQ24192 reported charging with a 500 mA USB input limit. Capacity fell under heavy load on this port. The battery temperature channel returned no data. |

### Fixes and limits

- **Suspend is unsafe for daily use.** An unplugged 30-second s2idle
  test returned after 36 seconds and the kernel recorded a successful
  cycle. The owner saw a black screen despite working sound. SDIO
  timed out, Wi-Fi failed and the compass stopped responding. A reboot
  restored the devices. The gauge and charger both reported
  `Discharging` unplugged and `Charging` after reconnection.
- The initial boot reserved 192 MB for graphics. After the boot scripts
  stripped `msm.vram`, the next boots used 128 MB. Aurora stalled at
  a spinner with zero rendered frames, DRM allocation errors (-28)
  and Skia flush failures. With 192 MB restored and the keep marker
  installed, a fresh Waydroid session rendered 34 Aurora frames again.
  Two DRM allocation errors still occurred. Interactive use through the
  Cheip launcher needs retesting.
- The original MAX17048 driver reported `Unknown` in sysfs and a
  changing integer in uevents. Patches 0044 and 0045 link the gauge to
  the BQ24192 and handle a missing status reading. With the revised DTB
  and module installed, both interfaces reported `Charging` over USB.
- The original ADC1 → DEC7 path captured the speaker tone. The vendor
  ADC1 → DEC6 route returned silence. With patch 0046, DEC6 also
  captured the tone in repeat tests. The package keeps DEC7 for
  compatibility with older kernels, sets ADC1 gain to 16 and primes
  the selected output with silence. The first test after reboot three
  detected 960 Hz on the default route.
- The jack watcher used to wait for four input events. It now reads
  one batch and checks ALSA after each change. Two simulated plug and
  unplug cycles passed. No wired headphones were available to test
  detection, physical switching or headphone sound.
- The MSS driver bound and loaded the modem firmware. For this test
  `rmtfs` used an empty directory in RAM with writes disabled, so no
  device-specific EFS data was available. The modem repeatedly crashed
  with `rmts_get_buffer api failed`. The service was stopped and its
  configuration restored. It remains disabled at boot. Starting
  ModemManager before NetworkManager let OpenRC supervise it and
  Polkit instead of losing the startup race to D-Bus. ModemManager
  found no modem. Calls, SMS and cellular data remain unavailable.
- Camera and Venus decoding are unverified. The D820 had no video device.
  Boot logged GPU clock warnings and early firmware lookup failures.
  Both Adreno firmware files loaded later and the shell used the GPU.
  The initial pstore was empty.

Earlier D821 testing on Cheip OS 0.6.34 with the stock pmaports kernel
confirmed display, touch, GPU, Wi-Fi, Bluetooth, battery and charging,
USB networking, power and volume keys, and sensors. The photographs
above are from that build.

## Credits

MSM8974 kernel patches adapted from
[`samsung-mondrianwifi`](../samsung-mondrianwifi) (koenieee),
[MahanHD/postmarketos-amami](https://github.com/MahanHD/postmarketos-amami),
[RobLymm/xperia-sirius-linux](https://github.com/RobLymm/xperia-sirius-linux),
and z3ntu's WCD9320 driver. Nexus 5 voltage tables and hardware wiring
from `LineageOS/android_kernel_lge_hammerhead`.
