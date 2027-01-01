"""Host tests for the D820 installer and device scripts. No phone required."""
import contextlib
import io
import os
from pathlib import Path
import runpy
import select
import shutil
import signal
import struct
import subprocess
import tempfile
import time
import unittest

DEVICE = Path(__file__).resolve().parent


class SparseTests(unittest.TestCase):
    def test_independent_offsets(self):
        split = runpy.run_path(str(DEVICE / "build/split-sparse.py"))["split"]
        self.assertEqual(split.__globals__["STRIDE"], 114688)
        split.__globals__["STRIDE"] = 3  # Exercise the boundaries with tiny images.
        with tempfile.TemporaryDirectory() as d, contextlib.redirect_stdout(io.StringIO()):
            image = Path(d) / "raw"
            for blocks in (1, 3, 4, 6, 7, 11):
                raw = b"".join(bytes([i]) * 4096 for i in range(blocks))
                image.write_bytes(raw)
                out = Path(d) / str(blocks)
                split(image, out)
                written = []
                self.assertEqual(len(list(out.iterdir())), (blocks + 2) // 3)
                for part in sorted(out.iterdir()):
                    with part.open("rb") as f:
                        header = struct.unpack("<I4H4I", f.read(28))
                        self.assertEqual(header[:7], (0xED26FF3A, 1, 0, 28, 12, 4096, blocks))
                        offset = 0
                        for _ in range(header[7]):
                            kind, _, count, size = struct.unpack("<2H2I", f.read(12))
                            self.assertGreater(count, 0)
                            if kind == 0xCAC1:  # RAW
                                self.assertEqual(size, 12 + count * 4096)
                                payload = raw[offset * 4096:(offset + count) * 4096]
                                self.assertEqual(f.read(size - 12), payload)
                                written.extend(range(offset, offset + count))
                            else:
                                self.assertEqual((kind, size), (0xCAC3, 12))  # DONT_CARE
                            offset += count
                        self.assertEqual(offset, blocks)
                        self.assertFalse(f.read(1))
                self.assertEqual(written, list(range(blocks)))
                with self.assertRaises(FileExistsError):
                    split(image, out)

    def test_invalid_images(self):
        split = runpy.run_path(str(DEVICE / "build/split-sparse.py"))["split"]
        with tempfile.TemporaryDirectory() as d:
            image, out = Path(d) / "raw", Path(d) / "out"
            for data in (b"", bytes(4095), struct.pack("<I", 0xED26FF3A).ljust(4096, b"\0")):
                image.write_bytes(data)
                with self.assertRaises(ValueError):
                    split(image, out)
                self.assertFalse(out.exists())


class DeviceScripts(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = dict(os.environ, PATH=f"{self.root}/bin:{os.defpath}")

    def file(self, name, text, executable=False):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        if executable:
            path.chmod(0o755)
        return path

    def script(self, name):
        # Run relative to the fixture, including globs and event device names.
        body = (DEVICE / "pkg" / name).read_text()
        for prefix in ("/sys/", "/run/", "/var/", "/proc/", "/dev/input/"):
            body = body.replace(prefix, "." + prefix)
        return body

    def stage(self):
        # Build a native helper in a copy. No install hooks or OpenRC.
        src = shutil.copytree(DEVICE / "pkg", self.root / "src")
        subprocess.run(["sh", "-ec", ". ./APKBUILD; build; package"], cwd=src, check=True,
                       env=dict(self.env, srcdir=str(src), pkgdir=str(self.root),
                                TMPDIR=str(self.root), CFLAGS="-O2 -Werror"))

    def test_package_and_boot_flags(self):
        self.stage()
        self.assertTrue(os.access(self.root / "usr/libexec/hammerhead-ui-hint", os.X_OK))
        helpers = self.root / "usr/libexec/cheip"
        self.assertTrue(os.access(helpers / "hammerhead-sleep-test", os.X_OK))
        self.assertFalse((helpers / "cheip-sleep").exists())
        conf = self.root / "usr/lib/kernel-cmdline.d/60-cheip-hammerhead.conf"
        args = " ".join(line for line in conf.read_text().splitlines() if not line.startswith("#"))
        boot = self.file("extlinux.conf", f"\tappend msm.vram=192m {args} pmos_root_uuid=test\n")
        rewrite = (DEVICE.parents[1] / "system/cheip-cmdline").read_text()
        rewrite = rewrite.replace("/usr/share/", "./usr/share/").replace("/var/lib/", "./var/lib/")
        for verbose in ("0", "1", "0"):
            results = []
            for _ in range(2):
                subprocess.run(["sh", "-ec", rewrite, "cheip-cmdline", boot.name], cwd=self.root,
                               env=dict(self.env, VERBOSE=verbose), check=True, capture_output=True)
                results.append(boot.read_text())
            self.assertEqual(*results)
            flags = results[0].split()
            self.assertIn("loglevel=7" if verbose == "1" else "quiet", flags)
            for flag in ("msm.vram=192m", "msm.vram_overflow=1", "cpuidle.off=1",
                         "module_blacklist=simpledrm", "lk2nd.pass-ramoops", "pmos_root_uuid=test"):
                self.assertEqual(flags.count(flag), 1, flags)

    def test_shell_scheduling(self):
        # Run the hint against a disposable shell and ordinary files.
        shell = self.script("shell.env").replace("/usr/libexec/", "./usr/libexec/")
        shell = shell.replace("/dev/dri/", "./dev/dri/") + """
            test "$SLINT_BACKEND" = linuxkms-skia-opengl
            test "$CHEIP_RENDERER" = gpu
        """
        subprocess.run(["sh", "-ec", shell], cwd=self.root, env=self.env, check=True)
        self.stage()
        card = self.file("dev/dri/card0", "frame")
        touch = self.file("dev/input/by-path/platform-f9924000.i2c-event", "touch")
        if "uclamp.min" not in Path("/proc/self/sched").read_text():
            self.skipTest("Host lacks scheduler utilization clamp reporting")
        # The shell must be back at the default even if the DRM device
        # disappears while the hint is active. Inspect the original thread.
        finish = """
            wait "$!"
            cat /proc/$$/sched > after-watch
        """
        with subprocess.Popen(["sh", "-ec", shell + finish], cwd=self.root,
                              env=self.env, start_new_session=True) as parent:
            try:
                sched = Path(f"/proc/{parent.pid}/sched")

                def expect(value, trigger=None):
                    until = time.monotonic() + 2
                    while time.monotonic() < until:
                        self.assertIsNone(parent.poll())
                        if trigger:
                            trigger.read_bytes()
                        for line in sched.read_text().splitlines():
                            if line.startswith("uclamp.min") and int(line.split()[-1]) == value:
                                return
                        time.sleep(0.01)
                    self.fail(f"UI utilization clamp did not reach {value}")

                expect(896, touch)
                expect(0)
                touch.unlink()
                expect(896, card)
                card.unlink()
                self.assertEqual(parent.wait(timeout=2), 0)
                self.assertRegex((self.root / "after-watch").read_text(),
                                 r"(?m)^uclamp\.min\s+:\s+0\s*$")
            finally:
                if parent.poll() is None:
                    os.killpg(parent.pid, signal.SIGTERM)

    def test_display_start(self):
        self.file("bin/sleep", "#!/bin/sh\nexit 0\n", True)
        light = self.file("sys/class/backlight/lcd-backlight/bl_power", "4\n")
        params = "sys/module/msm/parameters/"
        script = self.script("hammerhead-backlight.start") + "\nwait\n"

        def run():
            light.write_text("4\n")
            subprocess.run(["sh", "-ec", script], cwd=self.root, env=self.env, check=True)
            self.assertEqual(light.read_text(), "0\n")

        run()
        self.assertFalse((self.root / params).exists())
        summary = self.file(params + "gem_summary", "N\n")
        delay = self.file(params + "mdp5_cmd_defer_us", "0\n")
        for _ in range(2):
            run()
            self.assertEqual(summary.read_text(), "Y\n")
            self.assertEqual(delay.read_text(), "7500\n")

    def test_single_jack_event(self):
        self.file("sys/class/input/event4/device/name", "Nexus5 Headphone Jack\n")
        state = self.file("jack", "off")
        self.file("bin/amixer", """#!/bin/sh
case "$*" in
    *cget*) echo "values=$(cat jack)" ;;
    *cset*) echo "$*" >> mixer-log ;;
esac
""", True)
        event = self.root / "dev/input/event4"
        event.parent.mkdir(parents=True)
        os.mkfifo(event)
        with os.fdopen(os.open(event, os.O_RDWR), "wb", buffering=0) as stream:
            with subprocess.Popen(["sh", "-c", self.script("hammerhead-jack-watch")],
                                  stdout=subprocess.PIPE, cwd=self.root, env=self.env,
                                  start_new_session=True) as watcher:
                try:
                    for value in (None, 1, 0, 1, 0):
                        if value is not None:
                            state.write_text("on" if value else "off")
                            # armv7 input_event for EV_SW, then SYN_REPORT.
                            stream.write(struct.pack("<iiHHi", 0, 0, 5, 2, value) + bytes(16))
                        self.assertTrue(select.select([watcher.stdout], [], [], 2)[0])
                        self.assertEqual(watcher.stdout.readline().strip(), b"hp" if value else b"spk")
                        last = (self.root / "mixer-log").read_text().splitlines()[-1]
                        self.assertTrue(last.endswith("RX2 MIX1 INP1 RX2" if value else "SPK DRV Volume 6"))
                finally:
                    if watcher.poll() is None:
                        os.killpg(watcher.pid, signal.SIGTERM)

    def test_sleep(self):
        for cmd in ("mmcli", "pidof"):
            self.file("bin/" + cmd, "#!/bin/sh\nexit 1\n", True)
        self.file("sys/power/wakeup_count", "1")
        self.file("sys/class/power_supply/battery/capacity", "70")
        self.file("sys/class/power_supply/charger/type", "USB")
        cable = self.file("sys/class/power_supply/charger/online", "1")
        bl = self.file("sys/class/backlight/lcd-backlight/bl_power", "4")
        self.file("sys/class/rtc/rtc0/since_epoch", "12345")
        rtc = self.file("sys/class/rtc/rtc0/wakealarm", "14900")
        off = self.file("run/cheip-screen-off", "")
        self.file("var/log/cheip-sleep.log", "")
        power = self.file("sys/power/state", "")
        body = self.script("cheip-sleep")
        # Model the panel being unblanked by DRM before the helper resumes.
        self.assertIn("status=$?", body)
        resume = f"""status=$?
echo 0 > {bl.relative_to(self.root)}
case "$ON_WAKE" in
    user) rm run/cheip-screen-off ;;
    alarm) echo 18180 > {rtc.relative_to(self.root)} ;;
esac"""
        body = body.replace("status=$?", resume)

        def run(seconds, expected, wake=""):
            power.write_text("")
            p = subprocess.run(["sh", "-c", body, "helper", seconds], cwd=self.root,
                               env=dict(self.env, ON_WAKE=wake), capture_output=True, timeout=5)
            self.assertEqual(p.returncode, expected, p.stdout + p.stderr)
            self.assertEqual(power.read_text().strip(), "freeze" if expected == 0 else "")

        for bad in ("", "-1", "010", "0x0", "1" * 40):
            run(bad, 2)
        run("30", 3)
        cable.write_text("0")
        run("30", 3)
        run("0", 0)
        self.assertEqual(rtc.read_text(), "14900")
        self.assertEqual(bl.read_text().strip(), "4")
        rtc.write_text("")
        run("30", 0)
        self.assertEqual(rtc.read_text().strip(), "0")
        rtc.write_text("")
        run("30", 0, "alarm")
        self.assertEqual(rtc.read_text().strip(), "18180")
        rtc.write_text("")
        run("30", 0, "user")
        self.assertFalse(off.exists())
        self.assertEqual(bl.read_text().strip(), "0")


if __name__ == "__main__":
    unittest.main()
