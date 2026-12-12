#!/usr/bin/env python3
"""Build the window PNG and macOS icon from the desktop client's brand painter."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "crates/gui/assets/icon"


def main():
    if not shutil.which("iconutil"):
        raise SystemExit("render-icon: macOS iconutil is missing")
    with tempfile.TemporaryDirectory() as work:
        iconset = Path(work) / "airc.iconset"
        iconset.mkdir()
        subprocess.run(
            ["cargo", "test", "-p", "airc-gui", "--lib", "--locked", "--",
             "--ignored", "--exact", "icons::brand::tests::render_iconset"],
            env=dict(os.environ, AIRC_ICONSET=str(iconset)), cwd=ROOT, check=True,
        )
        bundle = Path(work) / "airc.icns"
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", bundle], check=True)
        shutil.copyfile(iconset / "icon_512x512.png", OUTPUT / "airc-512.png")
        shutil.copyfile(bundle, OUTPUT / "airc.icns")


if __name__ == "__main__":
    main()
