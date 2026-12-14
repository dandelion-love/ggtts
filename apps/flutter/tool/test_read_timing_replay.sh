#!/usr/bin/env bash
# Pure Dart replay verification: no model, phone, network or synthesis.
set -euo pipefail
app=$(cd "$(dirname "$0")/.." && pwd)
(cd "$app" && dart tool/test_replay_read_timing.dart)
python3 "$app/tool/test_build_read_timing_bundle.py"
