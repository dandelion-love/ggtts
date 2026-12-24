#!/usr/bin/env bash
# Deterministic backend control tests; no audio device is opened.
set -euo pipefail
app=$(cd "$(dirname "$0")/.." && pwd)
test_bin=$(mktemp "${TMPDIR:-/tmp}/ggtts-audio-control.XXXXXX")
shared_lib="${test_bin}.so"
trap 'rm -f "$test_bin" "$shared_lib"' EXIT
"${CXX:-c++}" -std=c++17 -Wall -Wextra -Werror -pthread \
  "$app/vendor/mp_audio_stream/ggtts_tests/control_test.cc" -o "$test_bin"
"$test_bin"
echo "audio control tests passed"

# The real ring and callback with fake devices: the handoff count and flush.
handoff_bin="${test_bin}.handoff"
trap 'rm -f "$test_bin" "$shared_lib" "$handoff_bin"' EXIT
"${CXX:-c++}" -std=c++17 -pthread -DMA_ENABLE_ONLY_SPECIFIC_BACKENDS -DMA_ENABLE_NULL -DGGTTS_TEST_ANDROID_FALLBACK \
  "$app/vendor/mp_audio_stream/ggtts_tests/handoff_test.cc" "$app/vendor/mp_audio_stream/src/mp_audio_stream.cc" \
  -o "$handoff_bin" -ldl -lm
"$handoff_bin"

# Exercise Android fallback through the real session wrapper with fake devices.
bash "$app/tool/test_audio_android_fallback_fake.sh"

"${CXX:-c++}" -std=c++17 -fPIC -shared -pthread \
  "$app/vendor/mp_audio_stream/src/mp_audio_stream.cc" -o "$shared_lib" -ldl -lm
python3 "$app/vendor/mp_audio_stream/ggtts_tests/session_wrapper_test.py" "$shared_lib"

# This exercises the real Dart isolates and FFI with fake native libraries.
# No model or audio device is opened.
if command -v "${FLUTTER:-flutter}" >/dev/null 2>&1; then
  "$app/tool/test_read_native_fixture.sh"
else
  echo "SKIP: Dart FFI read integration requires FLUTTER or flutter on PATH"
fi
