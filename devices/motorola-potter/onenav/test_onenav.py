#!/usr/bin/env python3
"""Run the actual OneNav state machine on a host with simulated firmware and GPIOs."""
import os
from pathlib import Path
import shlex
import subprocess
import tempfile


def check_startup(here, tmp):
    """Run the real local.d hook against a fake board without touching a kernel."""
    source = (here / "potter-onenav.start").read_text()
    for directory in ("/sys/module", "/proc/device-tree", "/var/lib/cheip"):
        (tmp / directory[1:]).mkdir(parents=True)
        source = source.replace(directory, shlex.quote(str(tmp)) + directory)
    params = tmp / "sys/module/firmware_class/parameters"
    params.mkdir(parents=True)
    (params / "path").write_text(str(tmp))
    board = tmp / "proc/device-tree/compatible"
    board.write_bytes(b"motorola,potter\0qcom,msm8953\0")
    hook = '''
        uname() { echo "$kernel"; }
        modprobe() { echo "$@"; return "$status"; }
        logger() { echo fallback; }
    ''' + source

    def run(kernel="7.1.3-msm8953-onenav1", status=0):
        return subprocess.run(
            ["sh", "-c", hook], env=dict(os.environ, kernel=kernel, status=str(status)),
            text=True, check=True, capture_output=True, timeout=5,
        ).stdout.splitlines()

    assert run() == []  # missing firmware
    (tmp / "fpctzappfingerprint.mdt").write_bytes(b"fixture")
    assert run() == []  # missing segments
    for i in range(7):
        (tmp / f"fpctzappfingerprint.b{i:02d}").write_bytes(b"fixture")
    assert run(kernel="other") == []
    assert run(kernel="7.1.3-msm8953") == []
    assert run() == ["potter-onenav"]
    assert run(status=1) == ["potter-onenav", "fallback"]
    disabled = tmp / "var/lib/cheip/onenav-off"
    disabled.touch()
    assert run() == []
    disabled.unlink()
    loaded = tmp / "sys/module/potter_onenav"
    loaded.mkdir()
    assert run() == []
    loaded.rmdir()
    board.write_bytes(b"motorola,other\0qcom,msm8953\0")
    assert run() == []
    print("OneNav startup guards and on-screen fallback passed")


def main():
    here = Path(__file__).resolve().parent
    source = (here / "potter-onenav.c").read_text()

    def section(start, end):
        first = source.index(start)
        return source[first:source.index(end, first)]

    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        # Keep all Linux and firmware calls out of this executable.
        (tmp / "events.h").write_text(
            section("enum nav_cmd {", "static int nav_transfer(")
            + section("enum nav_request {", "static bool nav_wanted(")
        )
        (tmp / "gate.h").write_text(
            section("#define ONENAV_ENABLE", "struct nav {")
            + section("static bool nav_wanted(", "static bool nav_ready(")
            + section("static long nav_enable(", "static const struct file_operations")
            + section("static int nav_wake(", "// The three Linux GPIOs")
        )
        (tmp / "session.h").write_text(
            section("static int nav_configure(", "enum { CE_CORE")
            + section("static bool nav_ready(", "static void nav_report(")
            + section("static int nav_read(", "// No clock, GPIO")
        )
        subprocess.run([
            os.environ.get("CC", "cc"), "-std=gnu11", "-O2", "-Wall", "-Wextra",
            "-Wno-unused-parameter", "-Werror", "-I", tmp, here / "mock.c", "-o", tmp / "test-onenav"
        ], check=True)
        subprocess.run([tmp / "test-onenav"], check=True, timeout=10)
        check_startup(here, tmp)


if __name__ == "__main__":
    main()
