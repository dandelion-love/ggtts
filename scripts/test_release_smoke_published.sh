#!/usr/bin/env bash
# scripts/release_smoke.sh published, with a stand-in gh: every published asset needs the sum its build recorded,
# except release-timings.json, which is written after the release is public and is checked only when its sum is
# there (release.yml hands that sum over only once the file is attached), and the three exact v1.0.9 manually
# attached benchmark assets, whose pinned hashes remain unattested.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin"
# The stand-in serves $MOCK_ASSETS as the release: download copies them, the release API reports each one's sha256
# as GitHub would, and every attestation verifies.
cat > "$tmp/bin/gh" <<'EOF'
#!/usr/bin/env bash
set -eu
: "${MOCK_FAIL_ATTEST:=}"
case "$1 ${2:-}" in
    "release download")
        dir= prev=
        for a in "$@"; do [ "$prev" = -D ] && dir=$a; prev=$a; done
        mkdir -p "$dir"
        cp "$MOCK_ASSETS"/* "$dir"/ ;;
    "api "*)
        for f in "$MOCK_ASSETS"/*; do
            printf '%s sha256:%s\n' "$(basename "$f")" "$(bash "$MOCK_ROOT/scripts/release_smoke.sh" sum "$f" | cut -d' ' -f1)"
        done ;;
    "attestation verify")
        [ -z "${MOCK_ATTEST_LOG:-}" ] || printf '%s\n' "$(basename "$3")" >> "$MOCK_ATTEST_LOG"
        [ "$(basename "$3")" != "$MOCK_FAIL_ATTEST" ] || { echo "planted attestation failure for $3" >&2; exit 1; } ;;
    *) echo "unexpected gh call: $*" >&2; exit 2 ;;
esac
EOF
chmod +x "$tmp/bin/gh"

real_sha256sum=$(command -v sha256sum)
cat > "$tmp/bin/sha256sum" <<'EOF'
#!/usr/bin/env bash
set -eu
if [ "${MOCK_LEGACY_DIGESTS:-0}" = 1 ]; then
    file=${@: -1}
    case "$(basename "$file")" in
        benchmark-fold5.json)
            if [ "${MOCK_TAMPER_FOLD5:-0}" = 1 ]; then
                printf '%s  %s\n' '0000000000000000000000000000000000000000000000000000000000000000' "$file"
            else
                printf '%s  %s\n' '7ba470d79ea148ab0938ecb3aef6b48216726356a1c41aa9d92e798d807bb08b' "$file"
            fi ;;
        benchmark-tabs9.json) printf '%s  %s\n' '7f1a7a6aaf1cad3163c95881862fc624993657bf859a7af96d5d1e189f878b9e' "$file" ;;
        benchmark-screens.zip) printf '%s  %s\n' 'bc3f8d62f86c594df27cbbefc3a682d05d963d0b7532242b890e20df76e99814' "$file" ;;
        *) exec "$MOCK_REAL_SHA256SUM" "$@" ;;
    esac
else
    exec "$MOCK_REAL_SHA256SUM" "$@"
fi
EOF
chmod +x "$tmp/bin/sha256sum"

failures=0
# A release with one built archive and its recorded sum; each case adds to it.
fresh() {
    rm -rf "$tmp/assets" "$tmp/sums"
    mkdir -p "$tmp/assets" "$tmp/sums"
    echo archive > "$tmp/assets/ggtts-x86_64-linux.tar.gz"
    bash "$root/scripts/release_smoke.sh" sum "$tmp/assets/ggtts-x86_64-linux.tar.gz" \
        > "$tmp/sums/ggtts-x86_64-linux.tar.gz.sha256"
}
timings() { echo '{"stages": {}}' > "$tmp/assets/release-timings.json"; }
expect() {
    local want=$1 label=$2 got=0
    PATH="$tmp/bin:$PATH" MOCK_ASSETS="$tmp/assets" MOCK_ROOT="$root" \
        MOCK_REAL_SHA256SUM="$real_sha256sum" MOCK_ATTEST_LOG="$tmp/attest.log" \
        bash "$root/scripts/release_smoke.sh" published v0.0.0-test o/r "$tmp/sums" > "$tmp/out" 2>&1 || got=$?
    if [ "$got" = "$want" ]; then
        echo "ok: $label (exit $got)"
    else
        echo "FAIL: $label: exit $got, expected $want"
        cat "$tmp/out"
        failures=$((failures + 1))
    fi
}

fresh; timings
expect 0 "release-timings.json published with no recorded sum (its sum upload failed)"

fresh
expect 0 "no release-timings.json at all (its write, attestation or attach failed)"

fresh; timings
bash "$root/scripts/release_smoke.sh" sum "$tmp/assets/release-timings.json" > "$tmp/sums/release-timings.json.sha256"
expect 0 "release-timings.json published with its correct recorded sum"

fresh; timings
printf '%064d  release-timings.json\n' 0 > "$tmp/sums/release-timings.json.sha256"
expect 1 "release-timings.json published with a wrong recorded sum"

fresh
echo other > "$tmp/assets/other.zip"
expect 1 "another asset published with no recorded sum"

fresh
printf '%064d  release-timings.json\n' 0 > "$tmp/sums/release-timings.json.sha256"
expect 1 "a sum recorded for a release-timings.json that was not published"

legacy_fresh() {
    rm -rf "$tmp/assets" "$tmp/sums"
    mkdir -p "$tmp/assets"
    echo fold5 > "$tmp/assets/benchmark-fold5.json"
    echo tabs9 > "$tmp/assets/benchmark-tabs9.json"
    echo screens > "$tmp/assets/benchmark-screens.zip"
}
expect_legacy() {
    local want=$1 label=$2 mock_hashes=$3 got=0
    shift 3
    : > "$tmp/attest.log"
    PATH="$tmp/bin:$PATH" MOCK_ASSETS="$tmp/assets" MOCK_ROOT="$root" \
        MOCK_REAL_SHA256SUM="$real_sha256sum" MOCK_ATTEST_LOG="$tmp/attest.log" \
        MOCK_LEGACY_DIGESTS="$mock_hashes" MOCK_TAMPER_FOLD5="${MOCK_TAMPER_FOLD5:-0}" \
        MOCK_FAIL_ATTEST="${MOCK_FAIL_ATTEST:-}" \
        bash "$root/scripts/release_smoke.sh" published "$@" > "$tmp/out" 2>&1 || got=$?
    if [ "$got" = "$want" ]; then
        echo "ok: $label (exit $got)"
    else
        echo "FAIL: $label: exit $got, expected $want"
        cat "$tmp/out"
        failures=$((failures + 1))
    fi
}

legacy_fresh
MOCK_FAIL_ATTEST=benchmark-fold5.json
expect_legacy 0 "the exact v1.0.9 benchmarks pass the pinned legacy path without attestations" 1 \
    v1.0.9 dandelion-love/ggtts
unset MOCK_FAIL_ATTEST
grep -q 'legacy hash verified; unattested' "$tmp/out" || {
    echo "FAIL: legacy success did not identify its unattested status"
    failures=$((failures + 1))
}
if grep -Eq 'benchmark-(fold5|tabs9)\.json|benchmark-screens\.zip' "$tmp/attest.log"; then
    echo "FAIL: the explicitly legacy assets were sent for attestation"
    failures=$((failures + 1))
fi

legacy_fresh
MOCK_TAMPER_FOLD5=1
expect_legacy 1 "a tampered v1.0.9 benchmark is refused even when GitHub reports its digest" 1 \
    v1.0.9 dandelion-love/ggtts
unset MOCK_TAMPER_FOLD5
grep -q 'not the v1.0.9 legacy hash' "$tmp/out" || failures=$((failures + 1))

legacy_fresh
MOCK_FAIL_ATTEST=benchmark-fold5.json
expect_legacy 1 "the legacy exemption does not apply to another tag" 1 \
    v1.0.8 dandelion-love/ggtts
unset MOCK_FAIL_ATTEST
grep -q 'gh attestation verify refused benchmark-fold5.json' "$tmp/out" || failures=$((failures + 1))

legacy_fresh
MOCK_FAIL_ATTEST=benchmark-fold5.json
expect_legacy 1 "the legacy exemption does not apply to another repository" 1 \
    v1.0.9 another-owner/ggtts
unset MOCK_FAIL_ATTEST
grep -q 'gh attestation verify refused benchmark-fold5.json' "$tmp/out" || failures=$((failures + 1))

legacy_fresh
rm "$tmp/assets/benchmark-tabs9.json"
expect_legacy 1 "the legacy release requires all three exact benchmark assets" 1 \
    v1.0.9 dandelion-love/ggtts
grep -q 'missing required legacy benchmark asset benchmark-tabs9.json' "$tmp/out" || failures=$((failures + 1))

legacy_fresh
mkdir -p "$tmp/sums"
for asset in "$tmp/assets"/*; do
    bash "$root/scripts/release_smoke.sh" sum "$asset" > "$tmp/sums/$(basename "$asset").sha256"
done
expect_legacy 0 "the same benchmark assets use ordinary sum and attestation checks when sums are supplied" 0 \
    v1.0.9 dandelion-love/ggtts "$tmp/sums"
for asset in "$tmp/assets"/*; do
    grep -Fxq "$(basename "$asset")" "$tmp/attest.log" || {
        echo "FAIL: ordinary attestation did not run for $(basename "$asset")"
        failures=$((failures + 1))
    }
done

[ "$failures" = 0 ] || { echo "$failures case(s) failed"; exit 1; }
echo "release_smoke published tests passed"
