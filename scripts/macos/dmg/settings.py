"""dmgbuild settings for the AiRC disk image (scripts/package-macos.sh).

Passed with -D app=<AiRC.app> -D readme=<README.txt> -D icns=<airc.icns>.
dmgbuild writes the Finder layout (window, icon positions) into the image, so
the build needs no Finder session and no AppleScript.
"""
import os

# `dmgbuild -D` values arrive in `defines`.
app = defines["app"]  # noqa: F821

# ULMO is LZMA: smaller than zlib (UDZO). hdiutil opens it on macOS 10.15 and
# later; AiRC needs 11.0 (LSMinimumSystemVersion).
format = "ULMO"
filesystem = "HFS+"
files = [app, defines["readme"]]  # noqa: F821
symlinks = {"Applications": "/Applications"}
# The read-me sits under the icons: it says how to open a build without a
# Developer ID signature.
icon = defines["icns"]  # noqa: F821

width, height = 540, 420
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
default_view = "icon-view"
arrange_by = None
window_rect = ((260, 260), (width, height))
icon_size = 128
text_size = 13
label_pos = "bottom"
icon_locations = {
    os.path.basename(app): (140, 150),
    "Applications": (400, 150),
    "README.txt": (width // 2, 320),
}
