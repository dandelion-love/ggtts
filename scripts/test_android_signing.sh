#!/usr/bin/env bash
# CI uses two disposable identities. Production secrets are never available here.
set -euo pipefail
dir=$(mktemp -d)
trap 'rm -rf -- "$dir"' EXIT
cp "$1" "$dir/app.apk"
script=$(dirname "$0")/android_signing.sh
reject() {
    if "$@"; then echo 'unexpected signing success' >&2; exit 1; fi
}
unset ANDROID_KEYSTORE_BASE64 ANDROID_KEYSTORE_PASSWORD
reject bash "$script" sign "$dir/app.apk"
reject bash "$script" verify "$dir/app.apk"
export ANDROID_KEYSTORE_PASSWORD=ci-only
for alias in first second; do
    keytool -genkeypair -alias "$alias" -keystore "$dir/$alias.p12" -storetype PKCS12 \
        -keyalg RSA -keysize 2048 -validity 3 -dname CN=ci -storepass:env ANDROID_KEYSTORE_PASSWORD
    export ANDROID_KEYSTORE_BASE64
    ANDROID_KEYSTORE_BASE64=$(base64 -w0 "$dir/$alias.p12")
    if [[ "$alias" = first ]]; then
        pin=$(keytool -exportcert -alias first -keystore "$dir/first.p12" -storepass:env ANDROID_KEYSTORE_PASSWORD | sha256sum | cut -d' ' -f1)
        sed "s/^expected=.*/expected=$pin/" "$script" > "$dir/test.sh"
        bash "$dir/test.sh" sign "$dir/app.apk"
        bash "$dir/test.sh" verify "$dir/app.apk"
        python3 "$(dirname "$0")/../apps/flutter/tool/android_version.py" "$2" \
            --apk "$dir/app.apk" --aapt "$ANDROID_HOME/build-tools/36.0.0/aapt"
        reject bash "$script" verify "$dir/app.apk"
    else
        reject bash "$dir/test.sh" sign "$dir/app.apk"
        bash "$dir/test.sh" verify "$dir/app.apk"
    fi
done
