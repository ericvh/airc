#!/usr/bin/env python3
"""Render AiRC's headless visual studies and package a portable review gallery."""

import argparse
import base64
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[1]


class Study(NamedTuple):
    title: str
    stem: str
    test: str
    suffixes: tuple = ("",)
    pages: tuple = (("", ""),)


# Gallery order matches the study numbers on the sheets. Use exact test names
# so rendering the gallery never runs profiling workloads.
BOTH = ("", "-pink")
OUTLINED = Study(
    "Outlined duotone", "airc-icons", "icons::outline_study::outlined_comparison", BOTH,
    (
        ("Overview", ""),
        ("Messages", "-messages"),
        ("People and channels", "-people"),
        ("Access and time", "-access"),
        ("Tools and forge", "-tools"),
        ("Controls", "-controls"),
        ("Formatting and checklists", "-formatting"),
        ("Settings and channels", "-settings"),
    ),
)
REFINEMENT = Study(
    "Icon refinement", "airc-refinement", "icons::outlined::refinement::icon_refinement",
    (*BOTH, "-mint"),
    (("Navigation", ""), ("Composer", "-composer"), ("Send button", "-send")),
)
BRAND = Study("Brand mark", "airc-brand", "icons::brand_study::brand_mark", (*BOTH, "-mint"))
MONOGRAM = Study(
    "Monogram", "airc-monogram", "icons::brand_study::monogram::monogram",
    (*BOTH, "-mint"), (("Bubble", ""), ("Ai", "-ai"), ("Letterforms", "-stem")),
)
FOLDED = Study("Folded Ai", "airc-folded", "icons::brand_study::monogram::folded_ai", (*BOTH, "-mint"))
PREVIEWS = Study("Reference previews", "airc-previews", "forge::preview::study::reference_previews")
STUDIES = [
    OUTLINED,
    Study("Icon styles", "duotone-styles", "icons::duotone::duotone_styles", BOTH),
    Study("Shade strength", "duotone-shades", "icons::duotone::duotone_shades", BOTH),
    Study("Icons in context", "duotone-context", "icons::duotone::duotone_context", BOTH),
    Study("Rail selection", "duotone-strategies", "icons::duotone::duotone_strategies", BOTH),
    Study("State pairs", "duotone-pairs", "icons::duotone::duotone_pairs", BOTH),
    Study("Rail contrast", "duotone-contrast", "icons::duotone::duotone_contrast", BOTH),
    Study("Glyph inventory", "airc-glyphs", "icons::inspector::glyph_inspector"),
    Study("Two-tone navigation", "airc-duotone", "icons::inspector::duotone_inspector"),
    Study("Accent tones", "airc-tones", "settings_window::inspector::accent_tones_board"),
    Study("Settings window", "airc-settings", "settings_window::inspector::settings_inspector"),
    Study("Channel window", "airc-channel", "channel_window::inspector::channel_inspector"),
    Study("Checklist progress", "airc-checklist", "message::body::tests::checklist_sample"),
    Study("Diff preview", "airc-diff", "message::body::tests::diff_sample"),
    Study("Patch review", "airc-patch", "patch::pane::tests::patch_sample"),
    REFINEMENT,
    BRAND,
    MONOGRAM,
    FOLDED,
    PREVIEWS,
]


def render(directory, selection):
    env = dict(os.environ, AIRC_BOARDS=str(directory), AIRC_STUDIES="1")
    env.pop("AIRC_GLYPHS_FILTER", None)
    tests = [study.test for study in selection]
    subprocess.run(
        ["cargo", "test", "-p", "airc-gui", "--lib", "--locked", "--",
         "--ignored", "--exact", "--test-threads=3", *tests],
        cwd=ROOT, env=env, check=True,
    )


def read_images(directory, stem, suffixes):
    images = []
    for suffix in suffixes:
        path = directory / f"{stem}{suffix}.png"
        png = path.read_bytes()
        if not png.startswith(b"\x89PNG\r\n\x1a\n") or not png.endswith(b"IEND\xae\x42\x60\x82"):
            raise ValueError(f"Incomplete PNG {path}")
        size = struct.unpack_from(">II", png, 16)
        if images and size != images[0]["size"]:
            raise ValueError(f"Accent dimensions differ for {stem}")
        images.append(dict(size=size, data=base64.b64encode(png).decode("ascii")))
    return images


def gallery(directory, selection):
    studies = []
    for study in selection:
        pages = [
            dict(title=title, images=read_images(directory, study.stem + tail, study.suffixes))
            for title, tail in study.pages
        ]
        studies.append(dict(title=study.title, pages=pages))
    template = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
    return template.replace("STUDY_DATA", json.dumps(studies).replace("<", r"\u003c"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/visual-studies")
    parser.add_argument("--gallery-only", action="store_true", help="reuse existing PNGs")
    single = parser.add_mutually_exclusive_group()
    single.add_argument("--outlined", dest="only", action="store_const", const=OUTLINED,
                        help="only the outlined icon comparison")
    single.add_argument("--refinement", dest="only", action="store_const", const=REFINEMENT,
                        help="only the icon refinement study")
    single.add_argument("--brand", dest="only", action="store_const", const=BRAND,
                        help="only the brand mark study")
    single.add_argument("--monogram", dest="only", action="store_const", const=MONOGRAM,
                        help="only the monogram refinements")
    single.add_argument("--folded", dest="only", action="store_const", const=FOLDED,
                        help="only the folded Ai study")
    single.add_argument("--previews", dest="only", action="store_const", const=PREVIEWS,
                        help="only the desktop reference previews")
    args = parser.parse_args()
    selection = [args.only] if args.only else STUDIES
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    if args.gallery_only:
        html = gallery(output, selection)
    else:
        # A missing or renamed test must not silently reuse an old sheet.
        with tempfile.TemporaryDirectory(dir=output) as directory:
            staging = Path(directory)
            render(staging, selection)
            html = gallery(staging, selection)
            for png in staging.glob("*.png"):
                png.replace(output / png.name)
    filename = {
        OUTLINED: "outlined.html", REFINEMENT: "refinement.html",
        BRAND: "brand.html", MONOGRAM: "monogram.html", FOLDED: "folded.html",
        PREVIEWS: "previews.html",
    }
    path = output / filename.get(args.only, "index.html")
    path.write_text(html, encoding="utf-8")
    print(path)


if __name__ == "__main__":
    main()
