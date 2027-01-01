#!/usr/bin/env python3
"""Offline host verification for devices/motorola-potter."""
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

DEV_DIR = Path(__file__).resolve().parent
REPO_ROOT = DEV_DIR.parent.parent
PKG_DIR = DEV_DIR / "pkg"
SHELL_ENV = PKG_DIR / "shell.env"


def run_shell_env(state_dir: Path, runtime_dir: Path, render_node: Path, shell_bin: Path):
    env = os.environ.copy()
    # The session already chose a generic backend before sourcing shell.env.
    env["SLINT_BACKEND"] = "linuxkms-software"
    env["CHEIP_RENDER_WIDTH"] = "999"
    env.pop("CHEIP_RENDERER", None)
    env["FD_MESA_DEBUG"] = "inorder"
    env.pop("SLINT_DRM_FLIP", None)
    env.pop("SLINT_SCALE_FACTOR", None)
    env.pop("GSK_RENDERER", None)
    env.pop("CHEIP_HAPTICS_OFF", None)
    env.pop("CHEIP_TOUCH_STRENGTH", None)
    env.update(
        {
            "CHEIP_STATE_DIR": str(state_dir),
            "XDG_RUNTIME_DIR": str(runtime_dir),
            "CHEIP_DRI_RENDER": str(render_node),
            "CHEIP_SHELL_BIN": str(shell_bin),
        }
    )
    # Use a fake read-only module tree, even on a host with its own vibrator.
    module_path = "/sys/module/qcom_spmi_haptics"
    assert SHELL_ENV.read_text().count(module_path) == 1
    fixture = runtime_dir / "shell.env"
    fixture.write_text(SHELL_ENV.read_text().replace(module_path, str(runtime_dir / "module")))
    script = (
        f'. "{fixture}"\n'
        'printf "CHEIP_HAPTICS_OFF=%s\\n" "${CHEIP_HAPTICS_OFF:-}"\n'
        'printf "CHEIP_TOUCH_STRENGTH=%s\\n" "${CHEIP_TOUCH_STRENGTH:-}"\n'
        'printf "CHEIP_RENDER_WIDTH=%s\\n" "${CHEIP_RENDER_WIDTH:-}"\n'
        'printf "SLINT_DRM_FLIP=%s\\n" "${SLINT_DRM_FLIP:-}"\n'
        'printf "SLINT_BACKEND=%s\\nCHEIP_RENDERER=%s\\nFD_MESA_DEBUG=%s\\n'
        'SLINT_SCALE_FACTOR=%s\\nGSK_RENDERER=%s\\n" '
        '"$SLINT_BACKEND" "$CHEIP_RENDERER" "${FD_MESA_DEBUG:-}" '
        '"$SLINT_SCALE_FACTOR" "$GSK_RENDERER"\n'
    )
    res = subprocess.run(["sh", "-c", script], env=env, text=True, capture_output=True, check=True)
    return dict(line.split("=", 1) for line in res.stdout.strip().splitlines())


def main():
    # 1. Upstream device_check.py
    dc = subprocess.run(
        [sys.executable, str(REPO_ROOT / "tools" / "device_check.py"), str(DEV_DIR)],
        text=True,
        capture_output=True,
    )
    assert dc.returncode == 0, f"device_check.py failed:\n{dc.stdout}\n{dc.stderr}"
    print("OK: tools/device_check.py")

    # 2. device.json
    dj = json.loads((DEV_DIR / "device.json").read_text())
    expected = {
        "codename": "motorola-potter",
        "arch": "aarch64",
        "pmos_device": "qcom-msm8953",
        "maintainer": "draumaz",
        "install": "fastboot",
    }
    for k, v in expected.items():
        assert dj.get(k) == v, f"device.json[{k!r}] = {dj.get(k)!r}, expected {v!r}"
    print("OK: device.json schema and values")

    # 3. install.json
    ij = json.loads((DEV_DIR / "install.json").read_text())
    fb = ij.get("methods", {}).get("fastboot", {})
    steps = fb.get("steps", [])
    assert isinstance(steps, list) and steps, "install.json missing methods.fastboot.steps"
    joined = json.dumps(ij).lower()
    for part in ("aboot", "modem", "persist"):
        assert part in joined, f"install.json should warn about {part!r}"
    print("OK: install.json schema and safety warnings")

    # 4. pkg/APKBUILD
    apkbuild = (PKG_DIR / "APKBUILD").read_text()
    assert re.search(r'^pkgname=["\']?cheip-device-motorola-potter["\']?$', apkbuild, re.M)
    assert re.search(r'^arch=["\']?noarch["\']?$', apkbuild, re.M)
    assert not re.search(r'^(provides|replaces|subpackages)=["\']?[^"\'\s]', apkbuild, re.M)
    m = re.search(r'^source="(.*?)"', apkbuild, re.M | re.S)
    assert m, "APKBUILD source= block not found"
    sources = m.group(1).split()
    assert sources, "APKBUILD source= list is empty"
    for name in sources:
        assert (PKG_DIR / name).is_file(), f"Missing APKBUILD source file: {name}"
    for hook in (
        "cheip-device-motorola-potter.post-install",
        "cheip-device-motorola-potter.post-upgrade",
    ):
        assert (PKG_DIR / hook).is_file(), f"Missing hook: {hook}"
    print(f"OK: pkg/APKBUILD ({len(sources)} source files present)")

    # 5. sh -n syntax checks
    scripts = [
        DEV_DIR / "build.sh",
        PKG_DIR / "shell.env",
        PKG_DIR / "potter-usb-ssh.start",
        PKG_DIR / "potter-bringup.start",
        PKG_DIR / "cheip-device-motorola-potter.post-install",
        PKG_DIR / "cheip-device-motorola-potter.post-upgrade",
    ]
    for s in scripts:
        subprocess.run(["sh", "-n", str(s)], check=True)
    print(f"OK: sh -n passed on {len(scripts)} scripts")

    # 6. shell.env backend fallback matrix
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        skia_bin = tmp / "cheip-shell-skia"
        skia_bin.write_bytes(b"ELF\x00Using Skia OpenGL renderer\x00Using Skia Software renderer\x00")
        noskia_bin = tmp / "cheip-shell-noskia"
        noskia_bin.write_bytes(b"ELF\x00femtovg only\x00")
        render_yes = tmp / "renderD128"
        render_yes.touch()
        render_no = tmp / "renderD128-missing"

        cases = []

        def case(name, *, backend="femtovg", width="720", fails=None, renderer=None,
                 gpu_off=False, has_render=True, has_skia=True, render_width=None,
                 module=None, faulted=None, haptics_off=False, vibration=False):
            st = tmp / f"state-{name}"
            rt = tmp / f"run-{name}"
            st.mkdir()
            rt.mkdir()
            if fails is not None:
                (rt / "gpu-ui-fails").write_text(f"{fails}\n")
            if renderer is not None:
                (st / "renderer").write_text(f"{renderer}\n")
            if render_width is not None:
                (st / "render-width").write_text(f"{render_width}\n")
            if gpu_off:
                (st / "gpu-ui-off").touch()
            if haptics_off:
                (st / "haptics-off").touch()
            if module:
                (rt / "module/parameters").mkdir(parents=True)
                (rt / "module/version").write_text(module + "\n")
                if faulted:
                    (rt / "module/parameters/faulted").write_text(faulted + "\n")
            got = run_shell_env(
                st, rt, render_yes if has_render else render_no, skia_bin if has_skia else noskia_bin
            )
            gpu = not backend.endswith("software")
            expected = {
                "CHEIP_HAPTICS_OFF": "" if vibration else "1",
                "CHEIP_TOUCH_STRENGTH": "2",
                "SLINT_BACKEND": f"linuxkms-{backend}",
                "CHEIP_RENDERER": "gpu" if gpu else "software",
                "FD_MESA_DEBUG": "inorder" if backend == "skia-opengl" else "",
                "CHEIP_RENDER_WIDTH": width if backend == "femtovg" else "",
                "SLINT_DRM_FLIP": "1",
                "SLINT_SCALE_FACTOR": "3",
                "GSK_RENDERER": "cairo",
            }
            assert got == expected, f"{name}: {got} != {expected}"
            cases.append(name)

        case("default")
        case("corrected", module="potter.1", faulted="N", vibration=True)
        case("unmatched", module="unknown", faulted="N")
        case("missing-fault-status", module="potter.1")
        case("fault-latched", module="potter.1", faulted="Y")
        case("paused", module="potter.1", faulted="N", haptics_off=True)
        case("unknown", renderer="unknown")
        case("no-skia", has_skia=False)
        case("skia-opt-in", renderer="skia", fails=0, backend="skia-opengl")
        case("skia-fails-1", renderer="skia", fails=1, backend="skia-opengl")
        case("skia-fails-2", renderer="skia", fails=2, width="")
        case("femtovg", renderer="femtovg")
        case("femtovg-noskia", renderer="skia", has_skia=False)
        case("femtovg-last-try", fails=2, width="", render_width="720")
        case("sw-fails-3", renderer="skia", fails=3, backend="software")
        case("sw-gpu-off", renderer="skia", gpu_off=True, backend="software")
        case("sw-no-render", has_render=False, backend="software")
        case("sw-no-skia", has_skia=False, gpu_off=True, backend="software")
        case("sw-override", renderer="software", has_skia=False, backend="software")
        case("invalid-width", render_width="999")
        for width in ("360", "450", "540", "720", "900", "1080"):
            case("width-" + width, width=width, render_width=width)

    print(f"OK: shell.env backend fallback matrix ({len(cases)} cases)")
    print("ALL OFFLINE CHECKS PASSED")


if __name__ == "__main__":
    main()
