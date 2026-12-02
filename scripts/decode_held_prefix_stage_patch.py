"""Restore the five whitespace-only unified-diff context lines exactly."""
import hashlib
import sys
from pathlib import Path

source, destination = map(Path, sys.argv[1:])
data = source.read_bytes()
marker = b'\n@@BLANK_CONTEXT@@\n'
if len(data) > 1024 * 1024 or data.count(marker) != 5:
    raise SystemExit('invalid diagnostic patch encoding')
decoded = data.replace(marker, b'\n \n')
if hashlib.sha256(decoded).hexdigest() != 'f02de98fbf41d26ddde078af5a3bcd05690e8338f1d5588b36911eb20d27bf5f':
    raise SystemExit('diagnostic patch digest mismatch')
with destination.open('xb') as output:
    output.write(decoded)
