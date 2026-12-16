# Android launcher check

The Flutter reader and demo now use the same 粵 artwork. On the Fold5 and Tab S9,
the launcher activity label changed from ggtts_app to ggtts. The stock launcher icon
had neither an adaptive layer nor a monochrome layer.

| Galaxy Z Fold5 | Galaxy Tab S9 |
| --- | --- |
| ![Fold5 launcher drawables](fold5.png) | ![Tab S9 launcher drawables](tab-s9.png) |

These are device renders from Android LauncherApps, using each display's density and
system icon mask. The left image shows the returned icon. The right previews its
monochrome layer with a fixed teal palette. The launcher chooses the actual theme
colours. No home screen or private app list was captured.

## Reproduce the comparison

1. Build the Flutter app from v1.0.10 and 3ed3bb03 with the same local signing
   identity. Set GGTTS_APPLICATION_ID_SUFFIX to .icon111 for both debug builds
   so the installed reader and its data stay separate.
2. Install the candidate on a clean test package. Query LauncherApps.getActivityList
   for that package. Check the single launcher activity's label, getIcon result
   and AdaptiveIconDrawable.getMonochrome. Render both layers to a bitmap.
3. Remove only the disposable test package. Install the baseline and place a
   sentinel in its shared_prefs directory. Use adb install -r to update it.
   Confirm the sentinel survives and repeat the capture. Both devices preserved
   the sentinel and returned identical clean and upgraded images.

| Device | Clean and updated PNG SHA-256 |
| --- | --- |
| SM-F946W | 7fabc2effec355a11da12f78bbacf952f8ca7231a3e3fa5c0d5d6d1a80fca030 |
| SM-X710 | 9ec5597b7963b0b1987b5a32eaec08108d76e4b9049399ebaeb239da94221d5c |

Run [the APK check](../../../scripts/check_launcher.py) separately on the Flutter
release and native demo APKs. Verify published signing compatibility before
updating a real installation. [Issue 1064](https://github.com/dandelion-love/ggtts/issues/1064)
tracks that decision. The local test covers only updates signed with the same key.
