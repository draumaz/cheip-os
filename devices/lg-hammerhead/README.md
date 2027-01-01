# Google Nexus 5 (`lg-hammerhead`)

> **Port in progress.** Cheip OS 0.6.48 boots on the D820 with lk2nd
> and the patched MSM8974 kernel. The owner confirmed that the display,
> touch and Aurora Store worked after a manual RTC wake. Automatic sleep
> is disabled. Cellular service and camera support are still missing.
> See [hardware tests](#hardware-tests) for the D820 results.

<p align="center">
  <img src="photos/welcome.jpg" width="24%" alt="First start on the Nexus 5">
  <img src="photos/home.jpg" width="24%" alt="Home on the Nexus 5">
  <img src="photos/lock.jpg" width="24%" alt="Lock screen on the Nexus 5">
  <img src="photos/about.jpg" width="24%" alt="About phone: LG Nexus 5, Cheip OS 0.6.34, kernel 6.16.12">
</p>

The D820 and D821 have an MSM8974 (Snapdragon 800, four Krait 400 cores
up to 2.26 GHz), 2 GB RAM, Adreno 330, a 1080×1920 IPS panel, BCM4339
Wi-Fi and a WCD9320 (Taiko) audio codec.

## Install

**Back up the phone first.** Installing Cheip OS replaces Android and
erases userdata. The [installer instructions](install.json) describe
the TWRP method.

1. Unlocked bootloader and TWRP.
2. In TWRP, write `lk2nd-lg-hammerhead.img` (`lk2nd-msm8974` built with
   `LK2ND_QCDTBS=""`) to the `boot` partition.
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

The host checks need Linux, a C compiler and Linux headers. They cover
split offsets, rejected inputs, package contents and boot flags. They
exercise the scheduling helper on a disposable shell and simulate
display startup, jack events and RTC wakeups in a temporary directory.

```sh
python3 devices/lg-hammerhead/test_offline.py
```

## What's here

- [`device.json`](device.json): status and what works.
- [`kernel/`](kernel/): patched `linux-postmarketos-qcom-msm8974` 6.16.12
  with `hammerhead.config` and 51 numbered patches.
  - Krait cpufreq + thermal throttling + L2 SAW voltage regulator
    (`900-1100 mV`) + L2 cache clock scaling, using exact Nexus 5
    `speed0`/`speed1`/`speed2` PVS `0..6` voltage tables from downstream
    `arch/arm/mach-msm/acpuclock-8974.c` (up to `2265.6 MHz` on speed1).
  - Adreno 330 behind `arm-smmu` (with downstream `kgsl_iommu` BFB
    registers), 128 MiB default VRAM carveout (192 MiB on the tested image),
    optional contiguous DMA buffers, MDP5/A3xx stability fixes,
    command-mode [frame pacing](#launcher-frame-pacing), a cheaper
    graphics memory report and an MSM8974 Venus driver patch.
    The D820 device tree has no Venus codec node.
  - Qualcomm MPM wakeup controller, CPU hotplug power collapse, RPM
    acknowledgments during suspend and `pstore`/`ramoops` crash log support.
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
    `module_blacklist=simpledrm cpuidle.off=1 lk2nd.pass-ramoops msm.vram_overflow=1`.
    `postmarketos-ui-cheip` puts simpledrm in the initramfs for the
    Lumia's UEFI framebuffer. Loading it early here stopped the boot
    before USB and the display came up.
    `cpuidle.off=1` avoids occasional Krait `cpu-spc` core freezes seen
    on MSM8974. [lk2nd at de1b35f](https://github.com/msm8916-mainline/lk2nd/blob/de1b35f/lk2nd/ramoops/ramoops.c)
    checks the OS command line for `lk2nd.pass-ramoops` before adding
    the reserved RAM node for crash logs.
  - `/usr/share/cheip/keep-msm-vram` preserves the stock device's
    `msm.vram=192m` argument. The MSM driver is built in. The overflow
    option allows extra contiguous allocations after reclaim fails.
    If an earlier install lost `msm.vram=192m`, restore it to the
    `append` line of `/boot/extlinux/extlinux.conf` before rebooting.
  - `shell.env` selects `linuxkms-skia-opengl` and `CHEIP_RENDERER=gpu`.
    It launches `hammerhead-ui-hint` as the shell user. The helper watches
    for reads from the touchscreen and DRM devices via inotify, without
    reading input data. During activity it raises the UI thread's minimum
    utilization hint to 896/1024. After 120 ms of quiet it clears the hint
    and blocks until the next event. Other threads and apps keep their
    defaults. The CPU governor and thermal limits stay in place.
  - `brcmfmac-hammerhead.conf` and `50-hammerhead-wifi.conf` configure
    the BCM4339. Bluetooth uses UART. Blacklisting `btsdio` prevents
    a second adapter with no suspend callbacks from appearing on SDIO.
  - `hammerhead-backlight.start` enables the optional [display
    optimizations](#launcher-frame-pacing) when the kernel supports
    them and turns the backlight on once after the shell starts.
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
- [`build.sh`](build.sh) builds `lk2nd-lg-hammerhead.img` with
  `LK2ND_QCDTBS=""`.
- [`build/prepare-aports.sh`](build/prepare-aports.sh): copies `kernel/`
  and `mesa/` into a pmaports checkout for `pmbootstrap`.

## Hardware tests

The D820 (16 GB, rev 11, HHZ11d) ran an unofficial Cheip OS 0.6.48
image from `7faebd8` with kernel `6.16.12 #21-postmarketos-qcom-msm8974`,
Mesa 26.3.3 and device package 0.4-r0. Testing began on 31 December 2026.
The device tree, two kernel modules, device scripts and later the kernel
itself were updated individually over SSH. The latest local kernel was
`6.16.12 #35` (kernel package revision 34). All 11 device files on
the phone matched the staged 0.4-r13 build. A complete image containing
these fixes still needs a separate test. The `tested` field is reserved
for an [OTA test-channel release](../../docs/OTA.md).

| Area | D820 result |
| --- | --- |
| Boot | Three consecutive warm reboots through lk2nd reached the GPU shell on each of `#32` and `#35`. On `#35` SSH returned in 59, 56 and 56 seconds. Wi-Fi, HTTPS, charging, compass reads and the UI helper passed each time. See [boot experiments](#boot-and-graphics) for earlier stalls. |
| Display and input | The owner completed setup and confirmed the home screen, touch and rotation. DRM listed 1080×1920 at 72 Hz. Measured [launcher frame pacing](#launcher-frame-pacing) was close to 59 Hz with Skia OpenGL. |
| Networking | USB networking, SSH, Wi-Fi association and HTTPS downloads worked. With the duplicate SDIO adapter disabled, the UART Bluetooth controller reported 54 discovery events in eight seconds. Pairing and Bluetooth audio are untested. |
| Sound and vibration | The owner heard the speaker and earpiece tones and felt the PWM vibrator. ALSA selected the earpiece manually. Both microphones captured a 960 Hz test tone. Speech quality, calls and wired headphones remain untested. |
| Android | Cheip's helper installed the ARM LineageOS 20 images. The first boot took about 54 seconds. SurfaceFlinger reported freedreno FD330 and OpenGL ES 3.0. Aurora Store launched and responded. See [Waydroid](#waydroid). |
| Sensors | IIO returned accelerometer, gyro, compass, pressure, light and proximity values. The separate Qualcomm sensor service timed out. |
| CPU and heat | All four cores reached 2265.6 MHz with schedutil. The driver exposes 26 frequencies starting at 300 MHz. Throttling began near 75 °C. The hottest sampled core reached 84 °C in a four-minute load test. The phone stayed responsive and cooled afterwards. |
| Power | MAX17048 capacity and voltage were readable. Gauge and charger both reported `Discharging` when unplugged and `Charging` after reconnection. The 500 mA USB input limit allowed the battery to drain under load. Battery temperature was unavailable. |

On the D821, earlier tests with Cheip OS 0.6.34 and the stock pmaports
kernel confirmed display, touch, GPU, Wi-Fi, Bluetooth, battery and charging,
USB networking, power and volume keys, and sensors. The photographs above
are from that build.

### Launcher frame pacing

On the D820 the panel accepted a new frame about every 16.96 ms
(roughly 59 Hz). The 72 Hz DRM mode describes the DSI timing. During
motion, use the actual transfer completions to check pacing. At rest
the launcher draws very few frames. The Skia overlay keeps the last
120-frame average and skips gaps of 250 ms or more.

On `#32`, the overlay reproduced the reported 47 FPS and 10 ms of
CPU time. Replaying two 4.2-second drags on `#35` raised the rate
of completed transfers from 50.73 to 58.94 FPS. With 310 ms pauses
between swipes the overlay rose from 47 to 56 FPS. It includes short
gaps between animations.

For a controlled comparison on `#35`, Aurora remained open in a
frozen Waydroid session. Both runs used the same simulated touches
at 120 Hz and the native 1080×1920 resolution. In the control run
the helper was paused, the UI utilization clamp reset and both new
kernel options disabled. A late interval means more than 25 ms
between MDP5 `PP_DONE` interrupts. The drag test counts only time
with a finger down. The swipes include the animation after release.

| Warm launcher test | Control | Tuned |
| --- | --- | --- |
| Two 4.2 s continuous drags | 55.63 FPS, 27 late out of 460 | 59.00 FPS, 0 late out of 492 |
| 16 alternating page swipes | 55.63 FPS, 33 late out of 563 | 58.95 FPS, 0 late out of 596 |

Two longer runs of 144 and 256 swipes averaged 58.93 FPS together.
The 99th percentile was 17.00 ms. Two of 15,075 intervals took
33.9 ms, both just after release. The median sampled Skia CPU times
were 7.2 and 7.0 ms. The hottest sampled core reached 75 °C. The
first two swipes after boot can still hitch. On the third boot four
intervals in the first 1.2 seconds took 34–51 ms.

Patch 0050 lets the next page flip prepare while the panel receives
pixels. Hardware programming and buffer cleanup still wait for the
current transfer to finish. The 7,500 µs delay before handoff limits
how early the shell samples input. In the 16-swipe comparison, the
estimated median time from a touch read to transfer completion
rose from 33.5 to 42.8 ms. The 95th percentile fell from 50.4 to
42.9 ms. These timings exclude the touch sensor and pixel response.

Patch 0051 reduces the cost of the shell's five-second graphics
memory check. With Waydroid loaded, reading the same five totals took
0.50 ms instead of 10.52 ms. Root retains the full debugfs report.
Both kernel options default to off. To disable them until reboot set
`mdp5_cmd_defer_us` to `0` and `gem_summary` to `N` under
`/sys/module/msm/parameters/` as root. The UI scheduling helper runs
independently and clears its hint on `SIGTERM`.

### Suspend

**Leave automatic sleep disabled.** The first unplugged 30-second
s2idle test returned after 36 seconds. The kernel recorded a successful
cycle, but the owner saw a black display and could still hear sound. SDIO
timed out, Wi-Fi failed and the compass stopped responding until reboot.

- With `keep-power-in-suspend` on SDHC2 and both MPU6515 supplies
  declared, Wi-Fi stayed associated and the compass returned all three
  axes after a USB sleep test. The Synaptics PLG218 still failed to
  resume with I²C error `-6`. Startup delays of 100 and 400 ms both
  failed on the second cycle.
- Patch 0044 keeps L22 and LVS3 powered while the RMI4 driver puts
  the controller into sensor sleep. LVS3 also supplies DSI. The extra
  standby power has not been measured.
- With that DTB and the original RMI4 driver, four consecutive USB
  tests woke after 18, 23, 18 and 13 seconds for 12-second RTC requests.
  No RMI4 resume errors appeared. The compass and HTTPS worked on each
  wake. A simulated power key restored brightness from 0 to 200.
- A subsequent 30-second request took 36 seconds on USB and 41 seconds
  unplugged. On the unplugged run, the owner confirmed that the display
  came back, touch worked and Aurora Store opened. The touch interrupt
  count increased and an HTTPS download succeeded after wake. No reboot
  was needed. Only manual s2idle and RTC wake have been verified.
- On USB, tracing showed two power domain callbacks waiting about five
  seconds each. Patch 0047 keeps the MSM8974 RPM interrupt enabled so
  those callbacks receive their acknowledgments. Both took under a
  millisecond on kernel `#31`. A 30-second request returned in 31 seconds
  and three consecutive 12-second requests took 13 seconds each. Wi-Fi,
  HTTPS and compass readings worked after each wake. The unplugged test
  above used the updated device tree on `#21`.
- After the three warm reboots on `#32`, the 30-second USB test again
  returned in 31 seconds. The alarm cleared, Wi-Fi and the compass
  worked and a simulated power key restored brightness from 0 to 200.
- With the display changes on `#35`, a 12-second USB test returned
  in 13 seconds. Wi-Fi reconnected, both UI watches survived and 12
  simulated swipes completed without a late frame after wake.
  Power-key wake from within s2idle remains untested.

For a manual test, run `/usr/libexec/cheip/hammerhead-sleep-test 30` as
root with the display off. The helper refuses to sleep with a cable
connected or when `/var/lib/cheip/no-sleep` exists. The USB tests used
a separate copy with the cable override. The helper preserves existing
RTC alarms. When DRM unblanks the panel on timer wake, it turns the
backlight off again if the shell still has the screen off.

### Waydroid

Installing the catalog APK for Aurora Store 4.8.6 with
`waydroid app install` took about two seconds. Android listed version
code 78 and Waydroid created the desktop entry. The Cheip Store install
button and account sign-in were not tested.

The first boot reserved 192 MiB for graphics. When the boot scripts
removed `msm.vram`, subsequent boots used 128 MiB. Aurora stalled at a
spinner with zero frames rendered, DRM allocation errors (`-28`) and
Skia flush failures. Restoring 192 MiB and installing the keep marker
brought back rendering. A fresh session rendered 34 Aurora frames,
with two DRM allocation errors. In a separate test, Android reported
the welcome screen and eight clickable controls. Two Tab presses moved
focus between controls and raised the frame count from 35 to 42.
The owner later opened Aurora from Cheip and confirmed it responded
after unplugged sleep. That boot still logged 63 DRM buffer allocation
failures and the shell reported dropped frames.

Patch 0048 adapts [Cheip's VRAM fallback](../../kernel/0011-msm-vram-overflow-to-cma.patch).
On `#31`, three allocation tests each reached 194 MiB of resident
graphics buffers. The CMA trace matched all nine extra 4 MiB allocations
to releases at the same page addresses. In a fresh Waydroid session,
Aurora rendered 34 frames and moved focus twice, reaching 42 frames.
There were no DRM allocation errors or new Skia flush failures in this
run. No Android account was used.

With 24 MiB of extra buffers held during Waydroid startup, resident
graphics memory peaked at 205 MiB on `#31` and 198 MiB on `#32`. The
test released the extra load when free CMA space dropped below 2 MiB.
On `#32`, Android allocated two 16 MiB fallback buffers. The kernel
reclaimed one during use and freed the other at shutdown. The trace
matched both releases. Both launches reached 42 frames with no new
allocation or flush errors. Sustained memory pressure is untested.

### Boot and graphics

Three warm reboots on the initial build took 55, 56 and 56 seconds
to reach SSH. Two starts with a 400 ms touchscreen delay later stalled
near the boot logo.
A temporary RAM boot restored access, and regular lk2nd boots resumed
after rolling back that experiment. A later test with 224 MiB VRAM and
320 MiB CMA also stalled before USB enumeration. The previous 192 MiB
setting was restored and the next normal boot reached SSH in 55 seconds.
Neither experiment is in the port. The cause of the stalls is unknown.

Specifying the 3D clock parent on the GPU SMMU in patch 0044 cleared
the boot and suspend clock warnings. Early Adreno firmware lookups
still failed, then both files loaded and the shell used the GPU.

MDP5 logged `pp done time out` at boot and during sleep transitions.
On `#31`, a trace showed 53 and 52 ms waits while the display controller
was disabled and its completion interrupt was unregistered. Patch 0049
skips those waits. On `#32` both took under 0.02 ms, active frames still
received their completion interrupts and the 12-second sleep test woke
in 13 seconds without the timeout.

With `lk2nd.pass-ramoops`, the kernel registered a 512 KiB ramoops area.
After a warm reboot, `/sys/fs/pstore/console-ramoops-0` contained the
previous kernel's restart message.

### Other fixes and limits

- The original MAX17048 driver reported `Unknown` in sysfs and a
  changing integer in uevents. Patches 0044 and 0045 link the gauge to
  the BQ24192 and handle a missing status reading. Both interfaces now
  report the same status.
- ADC1 → DEC7 captured the speaker tone. The vendor ADC1 → DEC6 route
  returned silence until patch 0046. The package keeps DEC7 for older
  kernels, sets ADC1 gain to 16 and primes the selected output with
  silence. The first capture after reboot three detected 960 Hz.
- The jack watcher used to wait for four input events. It now reads
  one batch and checks ALSA after each change. Two simulated plug and
  unplug cycles passed. Physical switching and headphone audio are
  unverified.
- The RMI4 F34 firmware updater does not recognize the touchscreen
  bootloader and returns `-22`. The PLG218 input device works. No
  touchscreen firmware was changed.
- The MSS driver bound and loaded the modem firmware. During testing,
  `rmtfs` used an empty directory in RAM with writes disabled. No
  device-specific EFS data was available. The modem repeatedly crashed
  with `rmts_get_buffer api failed`. The service was stopped and its
  configuration restored. It remains disabled at boot. Starting
  ModemManager before NetworkManager let OpenRC supervise it and
  Polkit. ModemManager found no modem. Calls, SMS and cellular data
  remain unavailable.
- Camera and Venus decoding are unverified. The D820 had no video device.

## Credits

MSM8974 kernel patches adapted from
[`samsung-mondrianwifi`](../samsung-mondrianwifi) (koenieee),
[MahanHD/postmarketos-amami](https://github.com/MahanHD/postmarketos-amami),
[RobLymm/xperia-sirius-linux](https://github.com/RobLymm/xperia-sirius-linux),
and z3ntu's WCD9320 driver. Nexus 5 voltage tables and hardware wiring
from `LineageOS/android_kernel_lge_hammerhead`.
The Wi-Fi and IMU supply changes follow
[Erik Peterson's hammerhead series](https://lore.kernel.org/r/20261222-b4-hammerhead-imu-mount-matrix-v3-0-46aa9bf73c9d@enser.io).
