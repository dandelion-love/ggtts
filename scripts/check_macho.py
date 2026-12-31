#!/usr/bin/env python3
"""Refuse a packed macOS file that would not start on a user's Mac.

  scripts/check_macho.py --packed DIR     # every Mach-O file under DIR
  scripts/check_macho.py FILE...          # these files

Each file must be a thin arm64 Mach-O, need no newer macOS than FLOOR (release.yml's MACOSX_DEPLOYMENT_TARGET), and
load only libraries macOS ships (/usr/lib, /System/Library) or the archive's own by rpath. A build host's Homebrew
library, or a dylib named by the build's own path, is refused by name. A file that is not a Mach-O is refused when named,
and skipped under --packed, where finding no Mach-O at all is a failure: nothing read is never a pass.
"""
import struct
import sys
from pathlib import Path

FLOOR = (14, 0)
MAGIC_64 = 0xFEEDFACF
ARM64 = 0x0100000C
LC_ID_DYLIB, LC_BUILD_VERSION = 0xD, 0x32
LOADS = {0xC, 0x80000018, 0x8000001F, 0x80000023}  # LOAD, LOAD_WEAK, REEXPORT and LOAD_UPWARD _DYLIB
SYSTEM = ("/usr/lib/", "/System/Library/")
OWN = {"@rpath/libggtts_ffi.dylib"}


def is_macho(data):
    return data[:4] in (b"\xcf\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xca\xfe\xba\xbe", b"\xce\xfa\xed\xfe")


def read(data):
    """(cpu type, minimum macOS or None, own name or None, [libraries]) of a thin 64-bit Mach-O."""
    if len(data) < 32 or struct.unpack_from("<I", data)[0] != MAGIC_64:
        raise ValueError("not a thin 64-bit Mach-O")
    cpu, _, _, commands = struct.unpack_from("<4I", data, 4)
    at, minimum, own, libraries = 32, None, None, []
    for _ in range(commands):
        if at + 8 > len(data):
            raise ValueError("truncated load commands")
        command, size = struct.unpack_from("<2I", data, at)
        if size < 8 or at + size > len(data):
            raise ValueError("bad load command size")
        if command == LC_BUILD_VERSION:
            version = struct.unpack_from("<I", data, at + 12)[0]
            minimum = (version >> 16, version >> 8 & 0xFF)
        elif command in LOADS or command == LC_ID_DYLIB:
            start = at + struct.unpack_from("<I", data, at + 8)[0]
            name = data[start:at + size].split(b"\0", 1)[0].decode()
            if command == LC_ID_DYLIB:
                own = name
            else:
                libraries.append(name)
        at += size
    return cpu, minimum, own, libraries


def problems(name, data):
    try:
        cpu, minimum, own, libraries = read(data)
    except (ValueError, struct.error, UnicodeDecodeError) as e:
        return [f"{name}: {e}"]
    found = []
    if cpu != ARM64:
        found.append(f"{name} is not arm64 (cpu type {cpu:#x})")
    if minimum is None:
        found.append(f"{name} does not say which macOS it needs")
    elif minimum > FLOOR:
        found.append(f"{name} needs macOS {minimum[0]}.{minimum[1]}; the release's floor is {FLOOR[0]}.{FLOOR[1]}")
    if own is not None and own not in OWN:
        found.append(f"{name} names itself {own}, which is not on a user's Mac")
    for library in libraries:
        if not library.startswith(SYSTEM) and library not in OWN:
            found.append(f"{name} needs {library}, which neither macOS nor the archive provides")
    return found


def main(args):
    if len(args) == 2 and args[0] == "--packed":
        root = Path(args[1])
        files = [(str(p.relative_to(root)), p.read_bytes()) for p in sorted(root.rglob("*")) if p.is_file()]
        files = [(n, d) for n, d in files if is_macho(d)]
    elif args and not args[0].startswith("-"):
        files = [(a, Path(a).read_bytes()) for a in args]
    else:
        print(__doc__, file=sys.stderr)
        return 2
    if not files:
        print("check_macho: found no Mach-O file to check", file=sys.stderr)
        return 1
    found = [p for name, data in files for p in problems(name, data)]
    for p in found:
        print(f"check_macho: {p}", file=sys.stderr)
    if not found:
        print(f"check_macho: ok: {len(files)} files run on macOS {FLOOR[0]}.{FLOOR[1]} arm64: "
              + ", ".join(n for n, _ in files), file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
