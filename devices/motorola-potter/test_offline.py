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
    env.pop("SLINT_BACKEND", None)
    env.pop("CHEIP_RENDERER", None)
    env.pop("FD_MESA_DEBUG", None)
    env.pop("SLINT_SCALE_FACTOR", None)
    env.pop("GSK_RENDERER", None)
    env.update(
        {
            "CHEIP_STATE_DIR": str(state_dir),
            "XDG_RUNTIME_DIR": str(runtime_dir),
            "CHEIP_DRI_RENDER": str(render_node),
            "CHEIP_SHELL_BIN": str(shell_bin),
        }
    )
    script = (
        f'. "{SHELL_ENV}"\n'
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
        skia_bin.write_bytes(b"ELF\x00Using Skia OpenGL renderer\x00")
        noskia_bin = tmp / "cheip-shell-noskia"
        noskia_bin.write_bytes(b"ELF\x00femtovg only\x00")
        render_yes = tmp / "renderD128"
        render_yes.touch()
        render_no = tmp / "renderD128-missing"

        def case(name, fails=None, renderer=None, gpu_off=False, has_render=True, has_skia=True,
                 want_backend="", want_renderer="", want_inorder=""):
            st = tmp / f"state-{name}"
            rt = tmp / f"run-{name}"
            st.mkdir()
            rt.mkdir()
            if fails is not None:
                (rt / "gpu-ui-fails").write_text(f"{fails}\n")
            if renderer is not None:
                (st / "renderer").write_text(f"{renderer}\n")
            if gpu_off:
                (st / "gpu-ui-off").touch()
            got = run_shell_env(
                st, rt, render_yes if has_render else render_no, skia_bin if has_skia else noskia_bin
            )
            assert got["SLINT_BACKEND"] == want_backend, f"{name}: backend {got} != {want_backend}"
            assert got["CHEIP_RENDERER"] == want_renderer, f"{name}: renderer {got} != {want_renderer}"
            assert got["FD_MESA_DEBUG"] == want_inorder, f"{name}: FD_MESA_DEBUG {got} != {want_inorder}"
            assert got["SLINT_SCALE_FACTOR"] == "3", f"{name}: scale {got}"
            assert got["GSK_RENDERER"] == "cairo", f"{name}: GSK_RENDERER {got}"

        case("skia-default", want_backend="linuxkms-skia-opengl", want_renderer="gpu", want_inorder="inorder")
        case("skia-fails-0", fails=0, want_backend="linuxkms-skia-opengl", want_renderer="gpu", want_inorder="inorder")
        case("skia-fails-1", fails=1, want_backend="linuxkms-skia-opengl", want_renderer="gpu", want_inorder="inorder")
        case("femtovg-fails-2", fails=2, want_backend="linuxkms-femtovg", want_renderer="gpu", want_inorder="inorder")
        case("femtovg-override", renderer="femtovg", want_backend="linuxkms-femtovg", want_renderer="gpu", want_inorder="inorder")
        case("femtovg-noskia", has_skia=False, want_backend="linuxkms-femtovg", want_renderer="gpu", want_inorder="inorder")
        case("sw-fails-3", fails=3, want_backend="linuxkms-software", want_renderer="software", want_inorder="")
        case("sw-gpu-off", gpu_off=True, want_backend="linuxkms-software", want_renderer="software", want_inorder="")
        case("sw-no-render", has_render=False, want_backend="linuxkms-software", want_renderer="software", want_inorder="")

    print("OK: shell.env backend fallback matrix (9 cases)")
    print("ALL OFFLINE CHECKS PASSED")


if __name__ == "__main__":
    main()
