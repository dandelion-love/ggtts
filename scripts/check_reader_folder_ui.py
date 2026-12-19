#!/usr/bin/env python3
"""Inspect an English fresh reader UI dump without interacting with a device."""
import sys
import xml.etree.ElementTree as ET

nodes = ET.parse(sys.argv[1]).findall(".//node[@package='dev.ggtts.ggtts_app']")
buttons = {n.get("content-desc") for n in nodes
           if n.get("enabled") == "true" and n.get("clickable") == "true"}
if not {"Download model", "Choose model or files"} <= buttons:
    raise SystemExit("Inconclusive: expected the English reader with no model installed")
if "Use existing folder" not in buttons:
    raise SystemExit("Missing folder reuse action on the fresh reader")
print("PASS: Use existing folder is enabled on the fresh reader")
