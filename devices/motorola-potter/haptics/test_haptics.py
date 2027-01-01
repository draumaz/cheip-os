#!/usr/bin/env python3
"""Exercise the patched worker and interrupt handler against a mock PMIC."""
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def main():
    if len(sys.argv) != 2:
        raise SystemExit("Usage: test_haptics.py path/to/upstream/qcom-spmi-haptics.c")
    upstream = Path(sys.argv[1]).read_bytes()
    if hashlib.sha256(upstream).hexdigest() != "fce63e32e38a59e7b78f0b64f851df64a39bc4109aeae791ae1b268033a0bc8d":
        raise SystemExit("Expected the unpatched msm8953-mainline v7.1.3-r0 driver")
    with tempfile.TemporaryDirectory() as temp:
        base = Path(temp)
        driver = base / "driver.c"
        driver.write_bytes(upstream)
        patch = Path(__file__).with_name("0001-potter-7.1.3.patch")
        subprocess.run(["patch", "--batch", "--fuzz=0", str(driver)], input=patch.read_bytes(), check=True)
        src = driver.read_text()
        assert re.search(r"HAP_SC_DEB_MASK,\s+HAP_SC_DEB_8_CYCLES\)", src)
        assert "haptics->current_limit = HAP_ILIM_400_MA;" in src
        assert "module_param(faulted, bool, 0444);" in src
        assert "rounddown(min_t(u32, val, HAP_VMAX_MAX_MV), HAP_VMAX_MIN_MV)" in src
        parts = [p for p in src.splitlines() if p.startswith("#define ")]
        for name in ["spmi_haptics_module_enable", "spmi_haptics_write_vmax",
                     "spmi_haptics_write_play_control", "spmi_haptics_stop_locked",
                     "spmi_haptics_sc_irq_handler", "spmi_haptics_work",
                     "spmi_haptics_quiesce", "spmi_haptics_close", "spmi_haptics_play_effect"]:
            match = re.search(r"^static \w+ " + name + r"\(.*?^\}", src, re.M | re.S)
            assert match, name
            parts.append(match.group())
        (base / "driver-under-test.inc").write_text("\n".join(parts))
        test = Path(__file__).with_name("mock.c")
        subprocess.run([os.environ.get("CC", "cc"), "-std=gnu11", "-Wall", "-Werror",
                        "-O2", "-I", temp, str(test), "-o", str(base / "test")], check=True)
        subprocess.run([str(base / "test")], check=True)


if __name__ == "__main__":
    main()
