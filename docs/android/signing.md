# Android reader signing

The Flutter reader (`dev.ggtts.ggtts_app`) uses this SHA-256 signing certificate fingerprint for releases after v1.0.13.

```text
25a178d447930125c902381240c6960395d4ae1f3096e48d06e56cf4c5d5f2aa
```

## Moving from an old install

The v1.0.10 through v1.0.13 downloads have different debug certificates. The new key cannot update those installations in place. Save anything you need outside app storage **before** uninstalling. If local data cannot be exported, keep the old installation until you have a recovery plan. The new app can reuse compatible model files in a shared folder through **Use existing folder**.

Download the Flutter Android APK from [Releases](https://github.com/dandelion-love/ggtts/releases). Local builds, CI artifacts and the separate debug sample use development signatures. Only the published Flutter reader carries this release identity.

## Release procedure

1. The Android build stages four files. The release workflow signs the reader on a fresh runner before calculating distribution checksums. Only the signing step receives the two environment secrets. The publish job checks the certificate again after collecting all release files. A missing secret or mismatched signature stops publication.
2. For two consecutive releases download each reader APK into a separate directory. Run `bash scripts/android_signing.sh verify path/to/reader.apk` on both with Android SDK Build Tools 36.0.0 under `ANDROID_HOME`. Both must verify against the fingerprint above. Compare APK hashes separately against each release.
3. On an isolated Android installation, install the first APK, change a preference, then run `adb install -r second.apk`. Reopen the reader and check the preference. Record both tag names, fingerprints and outcome on [#1064](https://github.com/dandelion-love/ggtts/issues/1064). Never uninstall to make this check pass.

## Key custody and recovery

Maintainers own the PKCS#12 file and password. GitHub Actions holds `ANDROID_KEYSTORE_BASE64` (single-line Base64) and `ANDROID_KEYSTORE_PASSWORD` in the `android-release` environment, restricted to tags matching `v*`. Restrict who can push release tags and review all signing workflow changes. Never provide these secrets to a PR, Gradle, the sample, or a build dependency.

GitHub secrets cannot serve as a recoverable backup. The initial recovery copy is protected by Windows DPAPI for the creating user under `%LOCALAPPDATA%\ggtts\signing\android-release.dpapi`. It contains UTF-8 JSON keyed by the two secret names, encrypted with CurrentUser and no extra entropy. Keep a separate encrypted backup in maintainer-controlled storage before retiring that account or machine. For recovery use that account to decrypt in memory, validate the PKCS#12 certificate against the pinned fingerprint and pipe each value directly to `gh secret set NAME --env android-release` in this repository. Never print, commit or upload a recovery file as an artifact.

If a secret is lost or rejected, stop publication and restore the same identity. Do not regenerate the key, change the pin to fit a new key, revert to debug signing, or move an existing release tag.
