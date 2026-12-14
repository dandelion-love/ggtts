#!/usr/bin/env bash
# scripts/release_smoke.sh published, with a stand-in gh: every published asset needs the sum its build recorded,
# except release-timings.json, which is written after the release is public and is checked only when its sum is
# there (release.yml hands that sum over only once the file is attached).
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
    "attestation verify") ;;
    *) echo "unexpected gh call: $*" >&2; exit 2 ;;
esac
EOF
chmod +x "$tmp/bin/gh"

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

[ "$failures" = 0 ] || { echo "$failures case(s) failed"; exit 1; }
echo "release_smoke published tests passed"
