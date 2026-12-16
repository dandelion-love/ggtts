#!/usr/bin/env python3
"""Check the actual APK, including release builds with shortened resource paths.

Requires Pillow and the Android SDK's aapt2. Run from the repository root:
python scripts/check_launcher.py path/to/app-release.apk --aapt2 path/to/aapt2
Pass --demo for the native demo APK.
"""
import argparse
import io
from pathlib import Path
import re
import subprocess
import zipfile

from PIL import Image

RES = Path(__file__).resolve().parents[1] / "android/launcher/res"
DENSITIES = ("mdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def resource(table, name):
    entry = re.search(r"(?m)^ +resource (0x\w+) " + re.escape(name) + r"\r?\n((?: +\(.*\n?)+)", table)
    require(entry, f"missing resource {name}")
    files = dict(re.findall(r"\(([\w-]+)\) \(file\) (\S+)", entry[2]))
    return entry[1], files, entry[2]


def verify(apk, aapt2, demo):
    def dump(*args):
        return subprocess.check_output([aapt2, "dump", *args, apk], encoding="utf-8")

    package = "ggtts.demo" if demo else "dev.ggtts.ggtts_app"
    badging = dump("badging")
    require(f"package: name='{package}'" in badging, "unexpected application ID")
    if not demo:
        require("application-label:'ggtts'" in badging, "wrong launcher label")
    table = dump("resources")
    icon, legacy, _ = resource(table, "mipmap/ic_launcher")
    foreground, layers, _ = resource(table, "mipmap/ic_launcher_foreground")
    background, _, colors = resource(table, "color/ic_launcher_background")
    require(colors.strip().lower() == "() #ffd3e3fd", "wrong launcher background")
    manifest = dump("xmltree", "--file", "AndroidManifest.xml")
    application = manifest.split("E: application ", 1)[1].split("E: ", 1)[0]
    for attr in ("icon", "roundIcon"):
        require(re.search(rf":{attr}\(0x\w+\)=@{icon}\b", application), f"wrong {attr}")
    require(set(legacy) == {*DENSITIES, "anydpi-v26"}, "unexpected launcher configurations")
    require(set(layers) == set(DENSITIES), "unexpected foreground densities")
    xml = dump("xmltree", "--file", legacy["anydpi-v26"])
    require("E: adaptive-icon " in xml, "missing adaptive icon")
    for name, ref in (("background", background), ("foreground", foreground), ("monochrome", foreground)):
        require(re.search(rf"E: {name} .*\n.*:drawable\(0x\w+\)=@{ref}\b", xml), f"wrong {name} layer")

    with zipfile.ZipFile(apk) as archive:
        for density in DENSITIES:
            for files, filename in ((legacy, "ic_launcher.png"), (layers, "ic_launcher_foreground.png")):
                source = RES / f"mipmap-{density}" / filename
                with Image.open(source) as expected, Image.open(io.BytesIO(archive.read(files[density]))) as actual:
                    # aapt2 may discard RGB under fully transparent pixels.
                    def pixels(image):
                        return image.convert("RGBA").convert("RGBa").tobytes()

                    require(expected.size == actual.size and pixels(expected) == pixels(actual),
                            f"{density}/{filename} differs from the shared Yue artwork")
    print(f"{package}: verified 10 images, adaptive, round and monochrome launcher")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("--aapt2", default="aapt2")
    parser.add_argument("--demo", action="store_true")
    args = parser.parse_args()
    verify(args.apk, args.aapt2, args.demo)

