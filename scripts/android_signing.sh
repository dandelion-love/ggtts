#!/usr/bin/env bash
# Sign only the Flutter reader on an isolated tag runner. Never source this file.
set +x
set -euo pipefail
umask 077
expected=25a178d447930125c902381240c6960395d4ae1f3096e48d06e56cf4c5d5f2aa
signer="${ANDROID_HOME:?}/build-tools/36.0.0/apksigner"
apk=${2:?reader APK required}

verify() {
    local report fingerprints
    report=$("$signer" verify --print-certs "$1") || return 1
    fingerprints=$(sed -nE 's/^Signer #[0-9]+ certificate SHA-256 digest: //p' <<<"$report")
    if [[ "$fingerprints" != "$expected" ]]; then
        echo "Unexpected Android release certificate" >&2
        return 1
    fi
    echo "Verified reader certificate SHA-256 $expected"
}

case "${1:-}" in
    verify) verify "$apk" ;;
    sign)
        : "${ANDROID_KEYSTORE_BASE64:?missing release keystore}" "${ANDROID_KEYSTORE_PASSWORD:?missing release password}"
        temp=$(mktemp -d)
        trap 'rm -rf -- "$temp"' EXIT
        printf '%s' "$ANDROID_KEYSTORE_BASE64" | tr -d '\r\n' | base64 --decode > "$temp/reader.p12"
        unset ANDROID_KEYSTORE_BASE64
        ANDROID_KEYSTORE_PASSWORD=${ANDROID_KEYSTORE_PASSWORD%$'\r'}
        "$signer" sign --ks "$temp/reader.p12" --ks-type PKCS12 --ks-pass env:ANDROID_KEYSTORE_PASSWORD \
            --v4-signing-enabled false --out "$temp/reader.apk" "$apk"
        unset ANDROID_KEYSTORE_PASSWORD
        verify "$temp/reader.apk"
        mv -- "$temp/reader.apk" "$apk"
        ;;
    *) echo "usage: $0 sign|verify READER.apk" >&2; exit 2 ;;
esac
