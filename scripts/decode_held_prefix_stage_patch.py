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
if hashlib.sha256(decoded).hexdigest() != '02c4c55c97b8b31180b832f45ef5dc99fd168c41bd4ce179f2f04fe597c201b5':
    raise SystemExit('diagnostic patch digest mismatch')
with destination.open('xb') as output:
    output.write(decoded)
