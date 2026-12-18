import importlib.util
import pathlib
import struct
import subprocess
import tempfile
import unittest
import warnings
import zipfile
from unittest.mock import patch

MODULE = pathlib.Path(__file__).with_name("check_android_apk.py")
spec = importlib.util.spec_from_file_location("apk_gate", MODULE)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


def elf(machine, tail=b"fresh"):
    data = bytearray(120)
    data[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<HH", data, 16, 3, machine)
    struct.pack_into("<Q", data, 32, 64)
    struct.pack_into("<HH", data, 54, 56, 1)
    struct.pack_into("<I", data, 64, 1)
    struct.pack_into("<Q", data, 64 + 48, 16384)
    return bytes(data) + tail


class GateTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = pathlib.Path(self.tmp.name)
        self.native = self.root / "native"
        self.contents = {}
        for abi, machine in gate.ABIS.items():
            data = elf(machine)
            folder = self.native / abi
            folder.mkdir(parents=True)
            (folder / "libggtts_ffi.so").write_bytes(data)
            self.contents[f"lib/{abi}/libggtts_ffi.so"] = data
            for name in gate.LITERT_LIBS:
                litert = elf(machine, name.encode())
                (folder / name).write_bytes(litert)
                self.contents[f"lib/{abi}/{name}"] = litert
        for name in gate.LITERT_NOTICES:
            self.contents[name] = b"notice"
        self.exports = set(gate.REQUIRED) | set(gate.REQUIRED_JNI)

    def stage_icl(self):
        for abi, machine in gate.ABIS.items():
            data = elf(machine, b"reference")
            (self.native / abi / gate.ICL_LIB).write_bytes(data)
            self.contents[f"lib/{abi}/{gate.ICL_LIB}"] = data
        for prefix, names, source in (
            ("assets/icl", gate.ICL_ASSETS, self.root),
            ("META-INF/ggtts/licenses", gate.ICL_NOTICES, self.root / "resources"),
        ):
            for name in names:
                path = f"{prefix}/{name}"
                data = name.encode()
                staged = source / path
                staged.parent.mkdir(parents=True, exist_ok=True)
                staged.write_bytes(data)
                self.contents[path] = data
        self.exports.add(gate.ICL_JNI)

    def run_gate(self, entries=None, require_icl=False):
        apk = self.root / "test.apk"
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", UserWarning)
            with zipfile.ZipFile(apk, "w") as archive:
                for name, data in entries if entries is not None else self.contents.items():
                    archive.writestr(name, data)
        def run(cmd, **kwargs):
            if cmd[0] == "nm":
                return subprocess.CompletedProcess(cmd, 0, stdout="\n".join(
                    "000001 T " + name for name in self.exports))
            pathlib.Path(cmd[3]).write_bytes(pathlib.Path(cmd[4]).read_bytes())
            return subprocess.CompletedProcess(cmd, 0)
        with patch.object(gate.subprocess, "run", side_effect=run):
            gate.verify(apk, self.native, "nm", "strip", require_icl=require_icl)

    def test_positive(self):
        self.run_gate()

    def test_missing_and_extra_and_duplicate_abi_refused(self):
        entries = list(self.contents.items())
        for bad in [entries[:1], entries + [("lib/armeabi-v7a/libggtts_ffi.so", elf(40))],
                    entries + [entries[0]]]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                self.run_gate(bad)

    def test_stale_and_wrong_arch_and_bad_elf_refused(self):
        key = "lib/arm64-v8a/libggtts_ffi.so"
        for data in (elf(183, b"stale"), elf(62), b"not ELF"):
            bad = dict(self.contents)
            bad[key] = data
            with self.subTest(data=data), self.assertRaises(ValueError):
                self.run_gate(list(bad.items()))

    def test_4k_alignment_and_missing_load_are_refused(self):
        key = "lib/arm64-v8a/libggtts_ffi.so"
        for replacement in (4096, 0):
            bad = dict(self.contents)
            data = bytearray(bad[key])
            if replacement:
                struct.pack_into("<Q", data, 64 + 48, replacement)
            else:
                struct.pack_into("<I", data, 64, 2)
            bad[key] = bytes(data)
            with self.assertRaises(ValueError):
                self.run_gate(list(bad.items()))

    def test_missing_export_refused(self):
        self.exports.remove("ggtts_render_opts")
        with self.assertRaisesRegex(ValueError, "ggtts_render_opts"):
            self.run_gate()

    def test_missing_jni_export_refused(self):
        self.exports.remove("Java_ggtts_Native_renderStreamOpts")
        with self.assertRaisesRegex(ValueError, "JNI exports: Java_ggtts_Native_renderStreamOpts"):
            self.run_gate()

    def test_library_without_any_jni_export_refused(self):
        self.exports -= set(gate.REQUIRED_JNI)
        with self.assertRaisesRegex(ValueError, "missing defined JNI exports"):
            self.run_gate()

    def test_missing_load_progress_export_refused(self):
        self.exports.remove("ggtts_load_opts_with_progress")
        with self.assertRaisesRegex(ValueError, "ggtts_load_opts_with_progress"):
            self.run_gate()

    def test_missing_load_cancellation_export_refused(self):
        self.exports.remove("ggtts_load_opts_cancellable")
        with self.assertRaisesRegex(ValueError, "ggtts_load_opts_cancellable"):
            self.run_gate()

    def test_missing_or_misaligned_litert_refused(self):
        for name in gate.LITERT_LIBS:
            key = f"lib/arm64-v8a/{name}"
            without = [(k, v) for k, v in self.contents.items() if k != key]
            with self.assertRaisesRegex(ValueError, name):
                self.run_gate(without)
            bad = dict(self.contents)
            data = bytearray(bad[key])
            struct.pack_into("<Q", data, 64 + 48, 4096)
            bad[key] = bytes(data)
            with self.assertRaisesRegex(ValueError, "16 KB"):
                self.run_gate(list(bad.items()))
        notice = gate.LITERT_NOTICES[0]
        with self.assertRaisesRegex(ValueError, "licence notices"):
            self.run_gate([(k, v) for k, v in self.contents.items() if k != notice])

    def test_complete_icl_package_passes(self):
        self.stage_icl()
        self.run_gate(require_icl=True)

    def test_icl_resources_must_be_unique_and_match_staged_bytes(self):
        self.stage_icl()
        entries = list(self.contents.items())
        for path, data in entries:
            if path.startswith("assets/icl/") or path.rsplit("/", 1)[-1] in gate.ICL_NOTICES:
                without = [(name, content) for name, content in entries if name != path]
                for bad in (without, entries + [(path, data)], without + [(path, b"x" * len(data))]):
                    with self.subTest(path=path), self.assertRaisesRegex(ValueError, path):
                        self.run_gate(bad, require_icl=True)

    def test_icl_library_is_required_for_exactly_both_abis(self):
        self.stage_icl()
        entries = list(self.contents.items())
        for abi in gate.ABIS:
            path = f"lib/{abi}/{gate.ICL_LIB}"
            without = [(name, data) for name, data in entries if name != path]
            for bad in (without, entries + [(path, self.contents[path])]):
                with self.subTest(abi=abi), self.assertRaisesRegex(ValueError, gate.ICL_LIB):
                    self.run_gate(bad, require_icl=True)
        extra = (f"lib/armeabi-v7a/{gate.ICL_LIB}", elf(40))
        with self.assertRaisesRegex(ValueError, gate.ICL_LIB):
            self.run_gate(entries + [extra], require_icl=True)

    def test_icl_library_must_match_architecture_and_stripped_bytes(self):
        self.stage_icl()
        path = f"lib/arm64-v8a/{gate.ICL_LIB}"
        for data, message in ((elf(62), "architecture"), (elf(183), "stripped native build")):
            bad = dict(self.contents)
            bad[path] = data
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                self.run_gate(list(bad.items()), require_icl=True)

    def test_icl_library_requires_encoder_jni(self):
        self.stage_icl()
        self.exports.remove(gate.ICL_JNI)
        with self.assertRaisesRegex(ValueError, gate.ICL_JNI):
            self.run_gate(require_icl=True)

    def test_fresh_input_missing_refused(self):
        (self.native / "x86_64" / "libggtts_ffi.so").unlink()
        with self.assertRaises(FileNotFoundError):
            self.run_gate()


if __name__ == "__main__":
    unittest.main()
