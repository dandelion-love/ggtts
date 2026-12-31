#!/usr/bin/env python3
"""check_macho.py on Mach-O headers built here, so its refusals are tested on any host."""
import contextlib
import io
import re
import struct
import tempfile
import unittest
from pathlib import Path

import check_macho as m


def macho(libraries=("/usr/lib/libSystem.B.dylib",), minimum=(14, 0, 0), own=None, cpu=m.ARM64, load=0xC, platform=1):
    def named(command, name):
        raw = name.encode() + b"\0"
        raw += b"\0" * (-len(raw) % 8)
        return struct.pack("<6I", command, 24 + len(raw), 24, 0, 0, 0) + raw
    commands = [named(load, name) for name in libraries]
    if own:
        commands.append(named(m.LC_ID_DYLIB, own))
    if minimum:
        commands.append(struct.pack("<6I", m.LC_BUILD_VERSION, 24, platform,
                                    minimum[0] << 16 | minimum[1] << 8 | minimum[2], 0, 0))
    body = b"".join(commands)
    return struct.pack("<8I", m.MAGIC_64, cpu, 0, 2, len(commands), len(body), 0, 0) + body


class CheckMacho(unittest.TestCase):
    def test_a_system_only_file_passes(self):
        self.assertEqual(m.problems("a", macho()), [])
        self.assertEqual(m.problems("a", macho(own="@rpath/libggtts_ffi.dylib")), [])
        self.assertEqual(m.problems("a", macho(minimum=(13, 3, 1))), [])
        self.assertEqual(m.problems("ggtts/_native.abi3.so", macho(own="/Users/runner/lib_native.dylib")), [])

    def test_each_fault_is_named(self):
        for data, says in (
            (macho(libraries=("/opt/homebrew/opt/libomp/lib/libomp.dylib",)), "needs /opt/homebrew/opt/libomp"),
            (macho(libraries=("/opt/homebrew/lib/x.dylib",), load=0x20), "needs /opt/homebrew/lib/x.dylib"),
            (macho(libraries=("/usr/lib/../local/lib/x.dylib",)), "needs /usr/lib/../local/lib/x.dylib"),
            (macho(minimum=(15, 0, 0)), "needs macOS 15.0.0"),
            (macho(minimum=(14, 0, 9)), "needs macOS 14.0.9"),
            (macho(platform=2), "built for platform 2, not macOS"),
            (b"\xca\xfe\xba\xbf" + b"\0" * 60, "not a thin 64-bit Mach-O"),
            (macho(minimum=None), "does not say which macOS"),
            (macho(own="/Users/runner/work/target/release/deps/libggtts_ffi.dylib"), "names itself /Users/runner"),
            (macho(cpu=0x01000007), "is not arm64"),
            (b"\x7fELF" + b"\0" * 60, "not a thin 64-bit Mach-O"),
            (macho()[:40], "bad load command size"),
        ):
            found = m.problems("a", data)
            self.assertEqual(len(found), 1, found)
            self.assertIn(says, found[0])

    def run_main(self, *args):
        with contextlib.redirect_stderr(io.StringIO()) as err:
            return m.main(list(args)), err.getvalue()

    def test_packed_reads_every_macho_and_nothing_read_is_not_a_pass(self):
        with tempfile.TemporaryDirectory() as d:
            Path(d, "README.md").write_text("text")
            self.assertEqual(self.run_main("--packed", d)[0], 1)
            Path(d, "lib").mkdir()
            Path(d, "ggtts-render").write_bytes(macho())
            self.assertEqual(self.run_main("--packed", d)[0], 0)
            Path(d, "lib", "libggtts_ffi.dylib").write_bytes(macho(libraries=("/usr/local/lib/x.dylib",)))
            code, err = self.run_main("--packed", d)
            self.assertEqual(code, 1)
            self.assertIn("lib/libggtts_ffi.dylib needs /usr/local/lib/x.dylib", err)
            Path(d, "lib", "libggtts_ffi.dylib").write_bytes(b"\xca\xfe\xba\xbf" + b"\0" * 60)
            self.assertEqual(self.run_main("--packed", d)[0], 1, "a universal file is refused, not skipped")

    def test_the_floor_is_the_workflows_deployment_target_and_the_wheels_tag(self):
        root = Path(__file__).resolve().parent.parent
        want = f"{m.FLOOR[0]}.{m.FLOOR[1]}"
        for workflow in ("ci.yml", "release.yml"):
            text = (root / ".github/workflows" / workflow).read_text()
            self.assertEqual(re.findall(r'^  MACOSX_DEPLOYMENT_TARGET: "(.*)"$', text, re.M), [want], workflow)
        self.assertIn(f"macosx_{m.FLOOR[0]}_{m.FLOOR[1]}_arm64", (root / "scripts/python_wheel.sh").read_text())


if __name__ == "__main__":
    unittest.main()
