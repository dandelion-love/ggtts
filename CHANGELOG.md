# Changelog

What changes for someone using ggtts, release by release: new options, changed file formats, changed output, and
new requirements. Internal refactors and test changes are not listed.

Each release has a section headed `## <tag> (<date published, UTC>)`. The release workflow publishes that section as
the release's notes, and refuses to publish a tag that has none (`scripts/publish_release.sh`). Add new entries under
**Unreleased**; at release the heading becomes the tag. A released section does not change afterwards:
`scripts/check_changelog.sh` holds each one to the hash recorded in `scripts/changelog-released.sha256`, so an entry
that a merge places under a released heading is caught.

## Unreleased

## v1.1.11 (2027-01-02)

**豬豬TTS in English too.** The reader's title is 豬豬TTS with a pig's snout in both display languages. Until now it showed only in Hong Kong Chinese ([#1570](https://github.com/dandelion-love/ggtts/issues/1570)).

**The last two things that only the old Android demo could do** ([#1534](https://github.com/dandelion-love/ggtts/issues/1534)):

- **Render later.** Add passages to a queue and press **Start**. They are rendered one by one into **Saved reads**, also with another app open or the screen off ([#1545](https://github.com/dandelion-love/ggtts/issues/1545)).
- **Feedback on your own reads.** In **Saved reads**, **Read options** and **Give feedback** open a page where you mark the Chinese characters that sound wrong. It stays on the phone until you share it ([#1546](https://github.com/dandelion-love/ggtts/issues/1546)).

**The Widgetbook site says that it is loading.** The [reader's stories](https://dandelion-love.github.io/ggtts/) need about 5 MB before the first one is drawn, and the page was white until then. It now says so, and names the fault if it cannot start ([#1565](https://github.com/dandelion-love/ggtts/issues/1565)).

**One button leads in the reader.** With a finished read of the text on the page, **Play** is the one filled button, also after you save or replay the read. Before, **Speak** was filled beside it again. For any other text it is **Speak**. A recording whose file is gone now says so and offers **Speak** instead of a player that does nothing, and a stopped read says so with the controls folded too ([#1559](https://github.com/dandelion-love/ggtts/issues/1559)).

**One card before the first voice.** When ggtts has no model yet, the reader shows one card with the voice, its download size and **Download model**. The text box, the sound controls and the play area come when the voice is ready. If you choose no folder or stop the download, the card says so and offers it again. Windows shows the same card without a folder ([#1560](https://github.com/dandelion-love/ggtts/issues/1560)).

**More of the page for a book** ([#1561](https://github.com/dandelion-love/ggtts/issues/1561)):

- **One menu for the book.** **Export audiobook**, **Change book** and **Close book** are in the menu (⋮) beside the title. If a book cannot be exported, the menu says why.
- **Less above the text.** The frame around the text is gone, and **Read to end of book** is one small button under the chapter bar.
- **About, the benchmark, listening tests and playback diagnostics** are at the end of **Settings**. The top bar has **Saved reads** and **Settings**.

**Settings are kept as you choose them** ([#1563](https://github.com/dandelion-love/ggtts/issues/1563)):

- **No Save button** for settings that take effect with the next read. Another model, or an option that the model is loaded with, shows **Apply and reload**. Android's text-to-speech gets another scheduler the next time the reader loads a model. Going back first asks once, also about a download and its size, and **Keep the current model** changes nothing. Saying no to a model's download also keeps the one in use.
- **A number that is not valid** says so at its field, and the last valid one stays.
- **The chapter list and the audiobook formats** open from the bottom of the screen.
- **Voice cloning** says "voice" throughout, and its errors are in plain words.

**Saved reads are cards with a player.** Each read shows how long it is. Press **Play** and its card gets the player: pause, skip 10 seconds, and see or move the position. Starting another read stops the first. On Android it also plays on with another app open. A recording that is empty or damaged says so, and an empty page says how to save a read ([#1562](https://github.com/dandelion-love/ggtts/issues/1562)).

**Known limitations.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)). When you leave the reader on Android, speech may be made more slowly; how much has not been measured. At the very first start, the full reader page shows for a moment before the setup card. Text that you share during the first download is lost if Android closes the app before the voice is ready ([#1577](https://github.com/dandelion-love/ggtts/issues/1577)). If you picked your own model files on Android instead of a published model, pick them again in **Settings** after you reinstall ggtts ([#1488](https://github.com/dandelion-love/ggtts/issues/1488)). If an in-app update says that ggtts is in use although it is not, stop any playback and try **Install** ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)).

**Device checks.** This version was released without a phone test or a GPU test. The Android reader was checked on emulators, and nobody has tried the new first start, book page or Settings on a phone or a Windows computer. The speech engine is the same as in v1.1.10. The [device check exceptions](https://github.com/dandelion-love/ggtts/releases/download/v1.1.11/benchmark-waiver.md) list what was and was not tested.

## v1.1.10 (2027-01-02)

**More the reader can do on Android** ([#1534](https://github.com/dandelion-love/ggtts/issues/1534)):

- **Read aloud from other apps.** Select text in any app and choose **Read aloud**, or open or share a `.txt` file. The text waits in the reader until you use it ([#1542](https://github.com/dandelion-love/ggtts/issues/1542)).
- **Share a saved read, or save it to Music.** In **Saved reads**, **Read options** (⋮) sends the audio file to another app or puts a copy in the phone's `Music/ggtts` folder. Saving to Music needs Android 10 or later ([#1543](https://github.com/dandelion-love/ggtts/issues/1543)).
- **Damaged model files are refused.** When you choose a model file by hand and it has the name of a published 1.7B model file, the reader checks that it is the same file ([#1544](https://github.com/dandelion-love/ggtts/issues/1544)).

**Listening to a book, chapter by chapter** ([#1520](https://github.com/dandelion-love/ggtts/issues/1520)):

- **Choosing a chapter moves the reading.** While you listen, pick a chapter from the list or use previous and next, and the reading goes on there. Before, only the text on the screen changed.
- **Full screen** has the chapter list, previous and next. A finished chapter shows its player in place of **Speak** and **Render**.
- **Each chapter has its own audio.** The player shows the recording of the chapter on the screen. The list marks the chapters that have audio, also after you open the book again.
- **Read to end of book goes on chapter by chapter** ([#1521](https://github.com/dandelion-love/ggtts/issues/1521)). When a chapter ends, the next one starts, also while another app is open. A chapter that has audio plays it. Before, the rest of the book became one long recording. **Stop** ends the whole reading. The app keeps up to 1 GB of the open book's unsaved recordings, about ten hours, and removes the oldest first.
- **A book opens where its text starts**, if the book says where that is, and no longer at its cover or contents.

**Listen with another app open.** On Android, a read now plays on when you switch to another app or turn the screen off ([#1516](https://github.com/dandelion-love/ggtts/issues/1516)). Pause, resume or stop it from the notification, the lock screen or your headphones. When you unplug the headphones, the read pauses; one that cannot be paused, such as a replay of saved audio, stops. Before, a live read stopped when you left the reader. Speech may be made more slowly while the reader is not on screen, so there can be more pauses; this has not been measured, and it has not been tried on a phone yet. A benchmark and a voice preview still stop when you leave.

**English and other languages with spaces are no longer cut inside words.** Long text is read in pieces of up to 45 characters, which suits Chinese. English, Russian, Korean and similar text was cut at the 45th character, or earlier in a live read, often in the middle of a word, so it came out broken. Such text is now split at the end of a sentence, else at a comma, else at a space, in pieces of up to about 120 letters ([#1390](https://github.com/dandelion-love/ggtts/issues/1390)). Chinese text is split as before, except that an English word in it stays whole. If you run an English audiobook again that was started or finished with an older version, its chapters are rendered again where the split has changed.

**Small fixes in the reader:**

- **Stop** in the notification was ignored while the reading moved to another chapter ([#1535](https://github.com/dandelion-love/ggtts/issues/1535)).
- After a voice preview, **Save read** is offered again for the text you read before it.
- An app update is no longer refused because a model is loading ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)).
- On Android, a benchmark or a voice preview stops when you leave its screen, also when a second ggtts screen is reading ([#1528](https://github.com/dandelion-love/ggtts/issues/1528)).

**Other scripts are judged and split by their own letters** ([#1390](https://github.com/dandelion-love/ggtts/issues/1390)). `--redraw` rejects audio that is far too long or too short for its text. It counted only Chinese characters and English letters, so good Korean, Japanese, Russian and accented audio was rejected and made again each time. It now counts the letters of every script. Arabic, Urdu and Hindi marks (، ؛ ؟ ۔ ।) end a sentence or a clause as the Chinese and English ones do. No one has listened to the difference yet. In a live read, a Chinese paragraph that ends in "……" is followed by a pause that is 0.3 seconds longer than before.

**豬豬TTS in Hong Kong Chinese.** With the reader in Hong Kong Chinese, its title is now 豬豬TTS, with a pig's snout beside it ([#1536](https://github.com/dandelion-love/ggtts/pull/1536)). In English, and under the app's icon, it is still ggtts.

**A calmer reader page** ([#1514](https://github.com/dandelion-love/ggtts/issues/1514)):

- **Fewer arrows:** the model row opens when you tap anywhere on it, and **Advanced sound controls** has no arrow. One arrow is left, on the right of the player, and it shows only when there is a read or something is running.
- **Roomier buttons:** **Speak** and **Render** share the width of the bar, and the language button is as tall as they are.
- **Text box:** with the controls folded, it is as tall as your text needs, and a long text leaves the title and the character count in view.
- **Models in Settings:** each card has the model's name and the same short facts in the same order: languages, download size, voices, and a note such as **Recommended** or **Pre-release**. The list of languages is under **Version and size**.

**A small Android sample replaces the native demo.** [`android/sample`](https://github.com/dandelion-love/ggtts/tree/main/android/sample) shows how to add ggtts to an Android app: load a model, type a line, speak it and stop it, in three Kotlin files ([#446](https://github.com/dandelion-love/ggtts/issues/446)). It is built from the AAR file, as your app would be. Releases now carry `android-sample-debug.apk` instead of `android-demo-debug.apk`. To read or listen on Android, use the reader, `flutter-android.apk`. Two things only the demo did are not in the reader yet: queue single passages to render for later ([#1545](https://github.com/dandelion-love/ggtts/issues/1545)), and take feedback on a read made on the phone ([#1546](https://github.com/dandelion-love/ggtts/issues/1546)). The old demo does not update to the sample: if you have it, save the recordings you want before you uninstall it. Its source is in the [v1.1.9 tag](https://github.com/dandelion-love/ggtts/tree/v1.1.9/android/demo). The sample has not been tried on a phone yet.

**Known limitations.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)). When you leave the reader on Android, speech may be made more slowly; how much has not been measured. In some tests of earlier versions on Android emulators, the in-app update stopped and said that ggtts was in use although it was not. Two possible causes are fixed, but the real one is not proven. If you see that message, stop any playback and try **Install** ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)). If you picked your own model files on Android instead of a published model, pick them again in **Settings** after you reinstall ggtts ([#1488](https://github.com/dandelion-love/ggtts/issues/1488)).

**Device checks.** This version was released without a phone test or a GPU test. The Android reader was checked on emulators. Nobody has listened to the changed splitting of English and other languages; a speech recognizer heard the words. The [device check exceptions](https://github.com/dandelion-love/ggtts/releases/download/v1.1.10/benchmark-waiver.md) list what was and was not tested.

## v1.1.9 (2027-01-01)

**Less on the screen.** Each screen of the reader now leads with the next step ([#1496](https://github.com/dandelion-love/ggtts/issues/1496)):

- **Finished reads:** **Play** is the main button. **Save read** and **Discard read** are smaller, above it.
- **While a read starts:** the buffer state and "Piece 0 of 2" are gone. The buffer state is under **Details**. The time left is in whole seconds.
- **First launch:** the model card shows only the download and the folder choice until a model is there. You can already paste a text or open a book.
- **Shared text:** the offer to use it is at the top of the page, and the page moves to it. When you use the text, the page moves to the text.
- **Books:** **Close book** replaces **Paste** and **Clear** under a chapter. **Undo** brings the book back.
- **Export audiobook** is on the page when a book is open. Without a book it is in the **More** menu.
- **Settings:** **Advanced** is closed until you open it, unless you have changed something there. The app version is below the models, and at the top when a newer version is known.
- **Playback diagnostics** is in the **More** menu, and the benchmark asks one short question.

**Updating ggtts in the background.** On Android, the download of a new ggtts version goes on when you switch to another app. A notification shows its progress, and another one says when the update is ready to install. This works for updates you start from v1.1.9 or later. Model downloads already worked this way ([#1499](https://github.com/dandelion-love/ggtts/issues/1499)).

**Known limitations.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)). In some tests on Android emulators, the in-app update stopped and said that ggtts was in use although it was not. If you see that message, stop any playback and try **Install** ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)). If you picked your own model files on Android instead of a published model, pick them again in **Settings** after you reinstall ggtts ([#1488](https://github.com/dandelion-love/ggtts/issues/1488)).

**Device checks.** This version was released without a phone test or a GPU test. The Android reader was checked on emulators. The [device check exceptions](https://github.com/dandelion-love/ggtts/releases/download/v1.1.9/benchmark-waiver.md) list what was and was not tested.

## v1.1.8 (2027-01-01)

**Choosing a model.** **Settings** has one card for each model. The Qwen3-TTS 1.7B card gives you the recommended version, which is the latest in 4-bit. Older versions and the 8-bit files are under **Version and size** on the selected card. If the files of the model you choose are not on your device, the reader tells you the size and asks before it downloads them. Before, choosing v0.0.6 could load v0.0.5 without saying so ([#1486](https://github.com/dandelion-love/ggtts/issues/1486)).

**After reinstalling on Android.** Android then no longer lets ggtts open your model folder. The reader now says so and offers **Allow folder access**. Choose the same folder, and your models load without a new download. Before, it said that the files were unavailable and offered to download them again ([#1485](https://github.com/dandelion-love/ggtts/issues/1485)).

**Low memory on Android.** When a model may need more memory than the device has free, the reader is meant to warn you and let you decide. The warning could fail to open, and then the model did not load. It opens now ([#1487](https://github.com/dandelion-love/ggtts/pull/1487)).

**Reading language.** A small button after **Render** shows the language of the next read, such as YUE for Cantonese or CMN for Mandarin. Tap it to choose another one that your model has ([#1493](https://github.com/dandelion-love/ggtts/issues/1493)).

**A tidier play area.** The sentence about **Speak** and **Render** is gone. Press and hold either button to see what it does. The colored "Frequency samples" strip under the timings of a read is gone too ([#1492](https://github.com/dandelion-love/ggtts/issues/1492)).

**Measure your computer.** `ggtts-render --benchmark` measures how fast your computer makes speech and prints a report of its hardware and the timings. It sends nothing. It prints a link that opens the report as a public GitHub issue, for you to read and submit if you want to share it. [How it works and what the report holds](https://github.com/dandelion-love/ggtts/blob/v1.1.8/docs/share-a-benchmark.md) ([#1477](https://github.com/dandelion-love/ggtts/issues/1477)).

**Known limitations.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)). In two tests on an Android 14 emulator, the in-app update stopped and said that ggtts was in use although it was not. If you see that message, stop any playback and try **Install** ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)). If you picked your own model files on Android instead of a published model, pick them again in **Settings** after you reinstall ggtts ([#1488](https://github.com/dandelion-love/ggtts/issues/1488)).

**Device checks.** This version was released without a phone test or a GPU test. The Android reader was checked on emulators. The [device check exceptions](https://github.com/dandelion-love/ggtts/releases/download/v1.1.8/benchmark-waiver.md) list what was and was not tested.

## v1.1.7 (2026-12-31)

**ggtts on Apple Silicon Macs.** This release adds a macOS arm64 archive (`aarch64-macos`) with `ggtts-render`, `ggtts-measure`, the Kitten tools and the C library, and a macOS arm64 Python wheel ([#1470](https://github.com/dandelion-love/ggtts/issues/1470)). They need macOS 14 or newer (tested on macOS 15) and render on the CPU. They do not use the Mac's GPU yet, and can be slower than real time: in four test runs, GitHub's shared 3-core Mac took 2.7 to 4.2 seconds for each second of speech. The files are not notarized by Apple, so macOS blocks them after a browser download until you [allow them once](https://github.com/dandelion-love/ggtts/blob/v1.1.7/docs/bindings/c.md#open-a-download-on-a-mac).

**Duration reports.** `ggtts-render --duration-report` now accepts a file inside a new `--report` folder that you reach through a symlink. It was refused before.

**The readers for Android and Windows** have no new features in this version.

**Known limitations.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)). In one test on an Android emulator, the in-app update stopped and said that ggtts was in use. If you see that message, stop any playback and choose **Install** ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)).

**Device checks.** This version was released without a phone test or a GPU test. The macOS files were tested on one of GitHub's shared Macs. The [device check exceptions](https://github.com/dandelion-love/ggtts/releases/download/v1.1.7/benchmark-waiver.md) list what was and was not tested.

## v1.1.6 (2026-12-31)

**Updating the Android reader from the app.** **Settings → App version** can check GitHub for a newer release, download it, check it against the published SHA-256 and hand it to Android, which asks you to confirm. The first time, Android also asks you to let ggtts install apps. **Check once a day** is off until you turn it on. Install v1.1.6 itself by hand. Over v1.0.14 or later, your saved reads and settings stay. Android refuses it over v1.0.13 or earlier: [save what you need first](https://github.com/dandelion-love/ggtts/blob/v1.1.6/docs/android/signing.md), because uninstalling deletes the app's data.

**Version and build number.** The information page (**ⓘ** in the Reader, or **Settings → About ggtts**) starts with the app's version and build number on Android and Windows.

**Clearer first steps on Android.** The first screen offers one main button, **Download model**, and says why Android asks for a folder. One progress bar covers the whole download. The book picker opens at Downloads, then where your last book was.

**Exporting an audiobook.** An export on Android now finishes. In v1.1.2 to v1.1.5 it could render the whole book and then stop with "Permission denied" (seen with v1.1.5 on an Android 16 emulator). With a book open, **Export audiobook** exports that book without asking for the file again. The format question says what M4B and FLAC are for, and on Android the progress bar follows the finished chapters.

**Leaving Settings.** If you changed the model or an advanced option and go back without saving, the reader asks whether to save or discard the change.

**Names.** **Roll** and **Pin voice** are now **Try another voice** and **Keep this voice**. **Licences** is **About ggtts**. The benchmark and the listening tests are in the **More** menu. The decoder and device profile are under **Model details** in the voice card. The model list describes every voice in the display language, and the Hong Kong Chinese labels use written Chinese throughout.

**Known limitation.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)).

**Device checks.** This version was released without a phone test. Reading, exporting an audiobook and updating the app were checked on Android emulators. The GPU checks were not repeated. The [device check exceptions](https://github.com/dandelion-love/ggtts/releases/download/v1.1.6/benchmark-waiver.md) list what was and was not tested. This release makes no speed claim.

## v1.1.5 (2026-12-29)

**Choosing a model.** Settings now shows the version and bit depth of each Qwen3-TTS 1.7B model. For v0.0.6, expand the language list to see which languages the publisher lists for the 4-bit or 8-bit model. The update adds Mandarin. Existing installs keep their selected model. To switch from v0.0.5, choose **Settings → Models → Update**.

**Continuing an audiobook on Android.** If you typed a custom codec path in Settings, **Continue export** now keeps the model you started the book with when that model is still installed. If the original model is gone, the reader uses the newer one when it supports the book’s language.

**Updating the Android reader.** Install the reader APK over v1.1.4 to keep your saved reads. Android Settings and diagnostic reports now show the app version, 1.1.5. The model version is separate.

**Known limitation.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)).

**Device checks.** The final version was released without a completed phone test. An earlier candidate with the same app code passed all 14 functional checks on a Galaxy Z Fold3. Both that run and the unfinished final run missed the speed limits for some text lengths. The Fold5 and Tab S9 were unavailable. The [device check exceptions](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.1.5/benchmark-waiver.md) list what was and was not tested. This release makes no speed claim.

## v1.1.4 (2026-12-25)

**Reading language** beside the voice now controls Speak and Render. Cantonese remains the default. The 1.7B model v0.0.6 adds Mandarin. The Android system text-to-speech service keeps its own settings.

**Known limitation.** The 1.7B voice can still omit the last words of a long passage ([#1432](https://github.com/dandelion-love/ggtts/issues/1432)). The update makes no speed claim.

**Benchmark coverage.** The Galaxy Z Fold5 and Tab S9 were unavailable for this release. The [reference benchmark exception](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.1.4/benchmark-waiver.md) covers only their missing reports and attachments. The Fold3 still has to meet the functional and speed requirements.

**Updating the app.** New installs use v0.0.6. Existing installs keep v0.0.5 and can keep reading offline. Saved reads still play. Unfinished audiobooks normally resume with the original model if its files are still available. On Android, choose a custom codec with the file picker. [Typing its path](https://github.com/dandelion-love/ggtts/issues/1436) can cause the rest of a book to use the newer model after an update. To add Mandarin, choose **Settings → Models → Update**. With the shared files in place, the download is 1.30 GB for the 4-bit model or 2.04 GB for the 8-bit model. The app reuses the codec and its LiteRT files. If the download stops or fails, you can still use v0.0.5. Both versions remain available after the update ([#1428](https://github.com/dandelion-love/ggtts/issues/1428)).

**Command line.** The default model is now v0.0.6, which also reads Mandarin ([#1428](https://github.com/dandelion-love/ggtts/issues/1428)). `hk-cantonese-1.7b` is its 4-bit talker and `hk-cantonese-1.7b-q8` its 8-bit one. Ask for Mandarin with `--language cmn`, or with `--read-language cmn` for one read. The [model card](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF) says how its languages were checked. The next run of `ggtts-render` with the default model downloads the new talker, 1.30 GB. The codec and its LiteRT export have not changed and are not downloaded again.

To stay on v0.0.5, use `--model hk-cantonese-1.7b-v0.0.5`, or `hk-cantonese-1.7b-v0.0.5-q8` for its 8-bit talker. Files that are already in the cache are used as they are. With no network and only v0.0.5 in the cache, `hk-cantonese-1.7b` is refused, and the message names v0.0.5 as the model that can be loaded now. A program that uses the C or Kotlin binding with downloads off gets the same refusal after it updates the library: it can load v0.0.5 by its new name, or ask the user and allow the download. [Moving from v0.0.5 to v0.0.6](https://github.com/dandelion-love/ggtts/blob/v1.1.4/docs/model-downloads.md#moving-from-v005-to-v006) has the details.

On Android, an audiobook export and the first read after it now open the model files again. Before, both named files that the app had already closed, so they could fail.

On a desktop, **Optimize** no longer downloads the default model when you have chosen another one.

`load.language` (`--language`) takes two more values: `yue` (Cantonese) and `cmn` (Mandarin) ([#1391](https://github.com/dandelion-love/ggtts/issues/1391)). On the Qwen3-TTS models ggtts downloads, `yue`, `zh` and no language are all Cantonese and render the same audio. Only the 1.7B model from v0.0.6 has Mandarin. The others refuse `cmn`, and the message says why. An older Hong Kong Cantonese talker file given by path still reads Cantonese with `zh`, and refuses `yue` because ggtts does not know that file. [What each language value means](https://github.com/dandelion-love/ggtts/blob/v1.1.4/docs/options.md#what-each-language-value-means) lists every value for every release.

Each read can have its own language ([#1391](https://github.com/dandelion-love/ggtts/issues/1391)). A new option, `render.read_language` (`--read-language`), takes the same values as `load.language` and applies to one read, so a program can read one text in Cantonese and the next in English without loading the model again. A read that gives no language is in the language the model was loaded with. A language the model does not have is refused before any audio is made. The message says why, and the model stays loaded. `ggtts-render` refuses a language that a released model does not have before it downloads the model. Only Qwen3-TTS takes the option. A Cantonese talker file that you give by path may refuse `yue` here and say to load it with `load.language` `yue`, because ggtts compares a file with its releases only when it loads one. `zh` works there without that. Audiobooks refuse the option: a book is read in one language, which `load.language` sets. Reads that do not give it sound the same as before.

A Qwen3-TTS file's own language table now decides which row each value uses. A file that declares `cmn` speaks Mandarin with no new version of ggtts. The released models declare the rows ggtts already used, so their audio does not change. A file whose table gives a language another row than before now renders with the file's row. A language the file does not name is refused when the file gives that language's built-in row to another language of this option. A malformed table is ignored with a warning in the log, and a language it puts on another row is refused.

The reader has a **Reading language** list beside the voice ([#1391](https://github.com/dandelion-love/ggtts/issues/1391)). It lists the languages the model's file declares, with Cantonese first on the Qwen3-TTS models ggtts downloads. A file that declares none is listed with Chinese, and with a language you had already chosen or set that ggtts can still ask it for. ggtts has not checked how well a model reads each language. Speak and Render read in the chosen language, and the choice stays when you change the model or restart the app. Roll plays its preview in Cantonese, Mandarin, English, or the Chinese of a file that does not say which one it speaks. If you have chosen another language, it changes the voice and plays nothing. If the model does not have the language, the reader says so and makes no audio. If you have chosen a language and the model takes none, the reader asks before it reads. With nothing chosen, the released models read as before. A model of your own whose file lists Cantonese separately from Chinese is now read in Cantonese until you choose another language. Before, it was read in its Chinese. The player of a finished read and Saved reads name the language it was made in. A read from a model that takes no language, or from before this, names none. An audiobook is exported in the chosen language too. On Android, **Continue export** goes on in the language the book was started in, on another model too. If it cannot, the reader says so and keeps the unfinished export. A book started in an earlier version has no language recorded, so it goes on in the one your model and settings give. On Windows, exporting to the same file again in another language renders every chapter again. The voice Android's text-to-speech uses does not follow the choice.

An audiobook export through the C ABI, which the reader app uses, now records the language and the sampler settings its model was loaded with. An export stopped under one language and continued under another starts its chapters again. Before, it mixed the two. The number of threads is not recorded, so changing it does not start the book again.

VoxCPM now requires at least two flow solver steps. A one-step setting returned the starting noise,
because the first step is idle. In timing reports, `flow_solve.calls` now counts evaluated estimator rows
across live draws. At the default ten steps and guidance 2, each patch counts 18 rows. Guidance 1 counts nine.

On Android, the released codec is now recognised when the app gives it as a file chosen in the system picker. Before, ggtts could not read it to check, and decoded on the CPU. Such a load now takes the codec's LiteRT export like any other, and decodes on the phone's GPU. For the released Qwen3-TTS models the export is a 228.5 MB download. With `load.codec_runtime` unset, ggtts downloads it once, and only when the load allows downloads (`load.offline` is not set) and the phone has an OpenCL driver for its GPU that the app can load. Without the driver, or when the export is missing and cannot be downloaded (for example, offline), the codec decodes on the CPU as before. Set `load.codec_runtime` to `ggml` to keep the old decoder and skip the download.

`ggtts-render` now creates the `--stream` file after the model has loaded. Before, a model that failed to load, or that refused `--language`, left the stream of an earlier run empty. A `--stream` path that cannot be created is therefore reported after the load.

Correction to the v1.1.3 notes: their Galaxy Z Fold3 speed figures came from an earlier build. On the released build, Qwen3-TTS texts of 15, 20 and 25 characters missed the limits set for them in the release check (median real-time factors of 1.49, 1.59 and 1.30), and texts of 30, 60, 100, 150 and 240 characters met theirs (1.45, 0.99, 0.64, 0.73 and 0.67). The [release page](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.1.3/release-page.md) has the corrected figures.

- **C ABI, Python and Kotlin:** the capability statement and each release in the model catalogue gain `languages`, `languages_missing`, `languages_unchecked` and `languages_defect`. A refused language is an argument error that names `load.language`, or `render.read_language` when a read asked for it. The render document takes `render.read_language`. The ABI version stays 22.
- **C ABI:** a release in the model catalogue that is a newer version of another one has `updates`: the older one's `id`, what the newer one `adds`, and the `files` the update downloads with their `size_bytes`.
- **Trace header and reports:** the timing and duration reports and the trace header gain `read_language`, only when a read gives it.
- **Rust:** `ggtts_core::languages` holds the rule. `Engine` gains `languages`, with an empty default, and `read_in`, which sets the language of the next read and refuses one by default. `RenderOptions` and `trace::Header` gain `read_language`. `ggtts_models::Release` gains `languages` and `updates`, `ggtts_qwen3_tts::engine::Voice` gains `release`, and `ggtts_fake::Settings` gains `language`, so code that builds one in full must name the new field. `ggtts_load::Tuning::language` is now an `Option<String>` (it was an `Option<&'static str>`), and a name outside the option's list reaches the engine, which refuses it. `ggtts_qwen3_tts::talker::language_id` still knows only the built-in names. `ggtts_models::QWEN3_TTS` and `QWEN3_TTS_Q8` are v0.0.6, and `QWEN3_TTS_V005` and `QWEN3_TTS_V005_Q8` are v0.0.5. `ggtts_models::update_files` lists what an update downloads.

## v1.1.3 (2026-12-24)

The reader's play area can shrink to one row, and it stays that way across reads and restarts until you expand it. The row and focus mode share one compact player: play and pause, back 10 s, forward 10 s, a position you can drag, and the time. Moving between the row, the full play area and focus mode does not interrupt playback. Stop, progress, an unsaved read and an error stay in view, and the text takes the room the play area frees. The Restart button is gone: drag the position to 0:00 instead. Quick skips add up, and Play at the very end starts again from 0:00.

With the play area shrunk to one row, back 10 s, forward 10 s and dragging also work while a read is still being made, within the part already made ([#1397](https://github.com/dandelion-love/ggtts/issues/1397)). The full play area and focus mode show them once the read is finished. Forward stops at the newest audio, the position bar shows how much is ready, and the highlighted sentence follows the move. A screen reader names the ready range. These controls are off with adaptive buffering or a playback prebuffer on. If playback itself fails after such a move while audio is still being made, the read ends and has to be started again.

On Android, pausing a read while it is still being made no longer ends it. Before, the read failed after about 30 seconds ([#1407](https://github.com/dandelion-love/ggtts/issues/1407)), or sometimes at once, when 20 s of audio was queued ([#1415](https://github.com/dandelion-love/ggtts/issues/1415)). A paused read now waits until you resume or stop it, the app leaves the screen (the screen turning off counts), or another app takes the audio. With adaptive buffering on, a long pause can still end a read once all its audio is made. When a call or another app's audio ends a read just after its last piece, the reader now gives the cause.

After a read is made, dragging the position straight after Pause is no longer ignored. If playback gets stuck near the end of a live read, after all its audio is made, the read now ends with an error after 60 seconds instead of 30, and its audio is not kept ([#1418](https://github.com/dandelion-love/ggtts/issues/1418)). If you had moved within the read, it ends after 30 seconds, and the audio is kept for you to save. With adaptive buffering or a playback prebuffer on, the limit has not changed.

VoxCPM2 and VoxCPM 1.5 redraw a chunk that comes out silent, up to twice at new seeds, instead of keeping it ([#1399](https://github.com/dandelion-love/ggtts/issues/1399)). This covers stories, books and every chunk of a live read that is rendered ahead of playback. A chunk heard as it is generated, such as the first under `render.stream_unit` `frame`, is drawn once. A runaway chunk, one far too long for its text, is still kept, and a render that sets `render.redraw` (`--redraw`) itself still redraws every rejection. In a live read forced to the batched scheduler (`--scheduler batched`), a silent chunk that comes after the narrator is set is redrawn only after the rest of the read has been generated, and every chunk after it waits with it.

VoxCPM's silence check now finds a chunk that is quiet from end to end. A chunk is now also silent when it has under 0.01 s a character louder than -60 dBFS, before the read is levelled. Other engines are checked as before. With VoxCPM2 and no chosen voice, a silent chunk no longer sets the narrator; the next spoken chunk of at least 1 s does.

A chunk that is still silent when it is kept is reported as not spoken, for every engine. `ggtts-render` warns with the chunk's index, and its duration report gains `not_spoken` per chunk. The reader does not show them yet ([#1400](https://github.com/dandelion-love/ggtts/issues/1400)), and the C book render does not return them.

As with every update, a book begun with an earlier build renders again from the start when resumed. Finish an audiobook export before updating, or it starts over. Cancelling an export, or one that fails, no longer leaves its old status on screen ([#1402](https://github.com/dandelion-love/ggtts/issues/1402)).

Correction to the v1.0.7 notes: on Android, the spoken sentence in a book is highlighted without adaptive buffering.

- **Rust:** `Profile` gains `redraw_on`, the verdicts it redraws, and `silence_floor`, the -60 dBFS rule above. `RenderOptions` and `ggtts-book`'s `ChapterPlan` gain `redraw_on`, and `BoundaryStreamEvent::ChunkComplete` and `ggtts-book`'s `ChapterOutcome::Written` gain `not_spoken`. Code that builds or fully matches these must name the new fields. `ggtts_book::manifest::Draws::holds_at` takes a third argument, `redraw_on`. The report returned by `ggtts-book`'s render functions lists each chapter's `not_spoken` chunks with their text. The new silence rule does not stop a trace recorded before this release from replaying.

- **C ABI 22** sets flag 16 on a boundary stream's chunk completion when the chunk was not spoken. Ignore completion flags you do not know. The Flutter binding exposes this one as `PlannedAudioBoundary.notSpoken`; the binding before this release refuses flag 16, so update it with the library. See the [binding notes](https://github.com/dandelion-love/ggtts/blob/v1.1.3/docs/bindings/c.md).

### Measured speed

No speed work ships in this release and no speedup is claimed. On the Galaxy Z Fold3, Qwen3-TTS texts of 15, 20, 30 and 60 characters did not get under the limits set for them in the release check (real-time factors of 1.00 to 1.69), much as in v1.1.1. A VoxCPM chunk that comes out silent takes up to two more draws. See the attached `benchmark-waiver.md` for coverage and limitations.

## v1.1.2 (2026-12-22)

The Android reader can export a chaptered audiobook in the background. A notification shows progress. The export keeps the book’s narrator and seed. If Android’s daily background limit interrupts the export, restarting with the same settings reuses completed chapters.

With VoxCPM2 you can describe the voice in the reader, with or without a reference voice. The description applies to every chunk.

The CLI can reuse CPU workers across VoxCPM graphs with `--cpu-threadpool persistent` (#1375). The default stays `per_compute`.

### Measured speed

In eight paired Fold3 CLI runs the opt-in setting reduced total render time by 17.3%. One text had a slower start and a longer gap. The Fold8 comparison is deferred. No speedup is claimed for default Android playback. See the attached `benchmark-waiver.md` for coverage and limitations.

## v1.1.1 (2026-12-22)

In the Android reader, a VoxCPM2 read with no voice chosen keeps one narrator. The first chunk of at least a second sets the voice, and every later chunk clones it. A book keeps that narrator across chapters and resumes. Saved reads and pinned voices keep it too, and deleting a pinned voice deletes the narrator it kept. In the CLI and every binding, `render.anchor` (`--anchor`) turns this on or off, and `render.anchor_out` (`--anchor-out`) writes a read's narrator to a file and `render.anchor_clip` (`--anchor-clip`) starts a read from one. An engine that cannot clone from a chunk, which is every engine but VoxCPM2, refuses a chunk reference rather than ignoring it.

The reader's voice selector lists every voice the loaded model can use: its speakers, the saved clip voices, and the generated voice where the model has no speakers. A seed row beside it shows the read's seed. Roll draws a new seed and plays a short preview in the new voice, and Pin keeps it. The seed is `render.seed_salt`, which the CLI and bindings already carried. A new option, `render.max_read_s` (`--max-read-s`), ends a read at that many seconds of audio. Roll's preview uses it.

Model downloads in the reader keep running while the app is in the background, with a progress notification. A download that a dropped connection interrupts shows as interrupted, not failed, and Resume continues from the bytes already kept, where the server allows it. Partial files for a model the catalog no longer offers are deleted. On Android 15 a stopped download no longer blocks every later download into the same folder. The provider there hides files whose names start with a dot and refuses to delete them, so download temporaries no longer start with a dot, and leftovers under the old names are cleaned up.

Once a model is ready, the reader's model card shrinks to one line, so the book's text has the screen, and a focus mode leaves only the text and a compact play bar. "Optimize for this device" is offered only where the release has a file for the device, and says why it failed when it does. Before, it failed on every engine but Qwen3-TTS.

When another app takes the audio, the reader says why the read stopped and offers Continue reading.

Pressing Stop after Android has interrupted the audio now ends the read as stopped. Before, it reported "Read failed" with "Audio cleanup failed".

After an update, a saved read renders again instead of replaying audio made by the earlier engine build. Reads saved before the FLAC fix in v1.0.3 are rewritten on first play, so they play on Android.

After a refused decoder runtime, the recovery button reads "Use the default decoder", which is what it does. For a catalog model with no LiteRT file for the CPU, Settings shows `litert-cpu` as unavailable.

VoxCPM runs on NVIDIA GPUs when ggtts is built with the `cuda` feature. On an RTX 3080 Ti, VoxCPM2's 4-bit model rendered a sentence in 0.62 to 0.66 times real time, against 2.15 to 2.21 on the CPU. The CUDA path was checked against the CPU path on VoxCPM 1.5 at f32, within the parity test's 1e-4. VoxCPM2's quantised files were not compared. A load that asks for `cuda` where none runs is refused, with a log line, instead of running on the CPU. Every engine now opens CUDA through one entry, and the first engine to open it settles the precision for the process. VoxCPM and Kitten-TTS 2 need full f32. If Qwen3-TTS has opened CUDA first, at its faster default, a later VoxCPM or Kitten-TTS 2 load on CUDA is refused rather than run at a precision it was not checked at. Setting `NVIDIA_TF32_OVERRIDE=0` and `GGML_CUDA_DISABLE_FUSION=1` before the process starts lets all three run together at f32.

### Measured speed

No speed work ships in this release. On the Galaxy Z Fold3, the release check read the Qwen3-TTS short texts (15 to 60 characters) more slowly than v1.1.0 did, at real-time factors of 1.05 to 1.74 against 1.00 to 1.54. That run did not let the phone cool between reads. In a run that let the phone cool before each build, every v1.1.1 median fell within v1.1.0's range at every size, so the difference is put down to the phone's temperature. Even then v1.1.0 started at about 23 °C and v1.1.1 at 33 °C, cooled from 40.5 °C, which favours v1.1.0. With three reads a size, a slowdown in the code of up to about 15% is not ruled out ([#1296](https://github.com/dandelion-love/ggtts/issues/1296); further runs: [#1295](https://github.com/dandelion-love/ggtts/issues/1295)). No speed figure is claimed for any phone but the Fold3. One change can affect it: a VoxCPM2 read with no voice chosen now clones every chunk after the first from up to 10 seconds of the first chunk's audio, so each of those chunks has a reference clip to process. Its cost on a phone was not measured. The desktop CUDA figures above come from one RTX 3080 Ti.

### Not checked in this release

Two reader checks on the Fold3 were not run, because each needs a person at the phone: a read continuing with the screen off ([#1283](https://github.com/dandelion-love/ggtts/issues/1283)) and a read with the phone folded ([#1300](https://github.com/dandelion-love/ggtts/issues/1300)).

## v1.1.0 (2026-12-20)

VoxCPM joins Qwen3-TTS and Kitten-TTS 2 as a third engine. The reader can install VoxCPM2 (multilingual, 48 kHz, 1.52 GB) or VoxCPM 1.5 (Chinese and English, 0.61 GB) and read with a voice cloned from a saved clip. The reader now refuses a download that does not fit the chosen folder, naming what is needed and what is free.

The reader offers a clip voice only while a model of the engine it was made for is loaded. Switching to another engine's model selects that model's default voice and says so; switching back selects the clip voice again. Before, the clip voice stayed selected and the read failed.

The reader imports a FLAC or WAV reference clip that the phone's own player cannot play: the clip's length is read from its header. Android's player refuses some valid FLAC files, which stopped the import on a Galaxy Z Fold3. A preview that cannot play now says so, and the clip stays imported. A WAV or FLAC whose header is missing or cut short is refused with a message naming the format.

A LiteRT export given as an open descriptor, as Android gives a file in a folder picked with the system picker, keeps its CPU weight cache: the cache is keyed through the descriptor, by the file it points at, so a later load maps the packed weights instead of packing them again. Before, such an export got no cache.

On Android, VoxCPM loads from a folder picked with the system picker. The app hands such a file over as an open descriptor (`/proc/self/fd/<n>`), and VoxCPM opened that path again, which Android refuses for a file the app may not read directly, so the load failed with "Permission denied". It now reads through the descriptor, as Qwen3-TTS and Kitten-TTS 2 already did. Loads by an ordinary path are unchanged.

VoxCPM renders about 1.5 times as fast on ARM phones. On a CPU with dot product, its 4-bit and 5-bit weights now run through ggml's blocked kernels, as Qwen3-TTS's q4_0 and q8_0 weights already do. On a Galaxy Z Fold3 the flow head went from 57 to 35 ms per call, and a render from 8.6 to 5.7 times real time. The weights and their precision are unchanged, but the arithmetic is not, so output on such phones differs from earlier releases while staying repeatable. `GGTTS_CPU_REPACK=0` restores the earlier path. Desktop x86 output is unchanged.

VoxCPM2's LiteRT flow head now loads on phones whose CPU flow head differs a little more from the desktop's. Its load check allows a difference of 1e-1, up from 2e-2, which a correct export on a Galaxy Z Fold3 exceeded (2.05e-2). The new figure sits between what correct exports reach and what a planted fault does (0.77 at the smallest), so a flow head with other weights (0.78) or LiteRT's GPU at fp16 (1.68) is still refused.

The model catalog now states the memory a load needs for every release, so the reader's low-memory warning also covers the 0.6B Cantonese model (about 2.0 GB) and the Cantonese Kitten-TTS 2 model (about 3.6 GB). Each figure is the peak resident memory of a load and a 20-character read on a desktop CPU with 4 threads.

A LiteRT CPU load that names a cache folder keys its weight cache on the export's full path and on a sample of its content, as well as its size and modification time. Two exports with the same file name in different folders no longer replace each other's cache on every load, and an export rewritten in place gets a new cache instead of loading the old packed weights. Caches in the older naming are removed on the first load and rebuilt once.

On Android, a LiteRT runtime (`litert-cpu`, `litert-gpu`, `litert-gpu-fp16`) no longer crashes when a thread that ran a model exits after the model is released. LiteRT's runtime and its GPU accelerator library, which LiteRT loads even for a CPU model, now stay loaded for the life of the process. Before, the accelerator's thread-exit cleanup ran after it was unloaded and the process died with a segmentation fault, after the audio was made but before it was written.

### Measured speed

On an unfolded Galaxy Z Fold3, all 14 device flows pass on this release candidate (ad21f65d). They download every engine's model into a picked folder, then read, replay and save from it, and they import a voice clip as WAV and as FLAC. The maintainer waived the live-read speed limits and the Galaxy Z Fold5 and Galaxy Tab S9 benchmarks for this release. Speed figures for other phones are not claimed. See the [results and exception](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.1.0/benchmark-waiver.md).

VoxCPM on a phone is much slower than real time: on the Galaxy Z Fold3, VoxCPM2's 4-bit model takes about 5.7 seconds per second of audio, so a live read pauses while it renders. Render a passage, then play it.

### What v1.1.0 supports

- VoxCPM2 and VoxCPM 1.5 on the CPU (ggml), through every scheduler, in the CLI, the library and the Android reader.
- A voice cloned from a saved clip, with or without its transcript as the model needs, imported as WAV or FLAC.
- In the reader: choosing the engine and the voice, and refusing a download that does not fit the chosen folder.
- VoxCPM's faster ARM path (ggml's blocked kernels) on phones with dot product.

### Optional, not on by default

- VoxCPM2's LiteRT audio decoder and flow head. They need separate export files, made with the scripts in `scripts/litert/`, and the reader does not offer them ([#1164](https://github.com/dandelion-love/ggtts/issues/1164)).

### Known limitations

- Speed was measured on one phone, a Galaxy Z Fold3. The Galaxy Z Fold5 and Galaxy Tab S9 runs are not done ([#1151](https://github.com/dandelion-love/ggtts/issues/1151), [#1165](https://github.com/dandelion-love/ggtts/issues/1165)), nor the memory warning before a load on a Fold5 and the audio-settings check on a Tab S9 ([#1211](https://github.com/dandelion-love/ggtts/issues/1211), [#823](https://github.com/dandelion-love/ggtts/issues/823)).
- The ARM speed-up above was measured only on a phone with dot product and no int8 matrix multiply (Snapdragon 888, 8x4 kernels). Newer phones such as the Fold5 and Tab S9 use the 8x8 kernels, which were not measured.
- In the reader, choosing the `litert-cpu` decoder for a catalog model is refused, since no catalog file runs on it. The offered fallback, "Use the ggml decoder", restores the default decoder rather than ggml ([#1269](https://github.com/dandelion-love/ggtts/issues/1269)).
- How VoxCPM2 uses a clip's transcript by default, and whether its 4-bit audio decoder ships, wait on listening checks; this release keeps the current defaults ([#1209](https://github.com/dandelion-love/ggtts/issues/1209), [#1214](https://github.com/dandelion-love/ggtts/issues/1214)). The LiteRT flow export matched to the 4-bit model is not shipped ([#1238](https://github.com/dandelion-love/ggtts/issues/1238)).

### A third engine: VoxCPM

- `--engine voxcpm` renders with VoxCPM 1.5 or VoxCPM2 from one GGUF (`--model`), in the layout of
  [`bluryar/VoxCPM-GGUF`](https://huggingface.co/bluryar/VoxCPM-GGUF). The file says which version it is. It runs on
  the CPU, through the same chunking, judging, trimming and joining as the other engines, and `ggtts-render
  --version` lists it in a build with engines. With no `--model` it downloads VoxCPM2's 4-bit file once (`voxcpm2-2b-q4k`, 1.52 GB, Apache-2.0) and verifies
  it; `--model voxcpm-1.5-0.8b-q4k` names VoxCPM 1.5's (0.61 GB). A path is used as given.
- It takes `--flow-steps` (1 to 100, unset 10), `--flow-guidance` (1 to 10, unset the file's own scale; 1 turns
  guidance off and halves the solver's work), `--temperature`, `--max-frames` or `--max-audio-s`, and a seed. It
  takes no style instruction, steering or speaker, and refuses each by name.
- `--voice` (`load.voice`) clones a voice from a recorded clip, 1 to 30 seconds of WAV or FLAC at any sample rate.
  Given the clip alone, VoxCPM2 takes its voice as a reference. Given a record of the clip and what is said in it
  (`{"format": "ggtts-voxcpm-voice-v1", "clip": "me.wav", "transcript": "..."}`), either version continues the
  clip, which also carries its language and accent. VoxCPM 1.5 needs the transcript and says so without one.
  A record may name the use itself, `"use": "reference"`, `"continuation"` or `"both"` (VoxCPM2 hears the clip
  ahead of the text and continues it too); a use the model or the record cannot serve is refused, saying why.
- The clip is encoded once. The result is kept beside the clip in a file named for the clip's content, the model
  and the use (`me.wav.<clip>-<model>-reference.voxcpm`), and later loads read it. Delete it freely.
- The capability statement gains `reference`: whether an engine that clones from a clip needs its transcript, and
  the sample rate it reads a clip at. The Android reader records a new reference at the loaded engine's rate.
- The reader lists VoxCPM's two releases with the others and installs them by the same download flow. A saved
  reference voice is used by VoxCPM as its clip and transcript (WAV or FLAC), and a new reference may leave the
  transcript out when the loaded engine does not need one. Flow steps and flow guidance appear in settings when
  the loaded engine declares a flow, within the range it states.
- The model catalog marks one release as the default a model picker starts on, though each engine may have a
  default of its own.
- `--stream-unit frame` plays a chunk as it is made: the decoder is causal, so the audio is the same samples as the
  chunk decoded whole.
- It runs every scheduler. `--scheduler overlapped` decodes a chunk on its own thread while the next is drawn, and is
  what `auto` picks. `--scheduler batched` draws four chunks a pass, a chunk that stops handing its row to the next,
  and decodes each row patch by patch as it is made (`--batch-decode carried`, which `auto` picks). A chunk drawn in
  a batch is the chunk drawn alone. On a desktop CPU a batched story read 19% faster than a sequential one on VoxCPM
  1.5 and 11% faster on VoxCPM2, most of it from decoding on another thread; `crates/ggtts-voxcpm/DESIGN.md` has the
  timings for one, two and four rows.
- Its story profile is a draft (`draft/voxcpm`); `crates/ggtts-voxcpm/DESIGN.md` says where each number comes from.
- `--temperature` and `--max-frames` were Qwen3-TTS's alone and are now refused by an engine that does not declare
  them naming both engines that do.
- `--decoder-threads` (`load.decoder_threads`) now sets VoxCPM's audio decoder threads too, under the same cap as
  Qwen3-TTS's: the decoder and generation together ask for no more CPUs than the process may use, since they run at
  once. Unset is `--threads`, capped. Before, VoxCPM refused the option and its decoder took `--threads` uncapped
  beside generation, asking for twice the CPUs on a phone.
- `ggtts-render --version` lists `cuda` only for an engine that runs on it: a CUDA build lists `engine voxcpm
  backends cpu`, where it listed `cpu,cuda` for an engine that refuses `--device cuda`.
- A read streamed by frame (`--stream-unit frame`) now reports `render-timing`. Its trace writes each draw's decoder
  time as a `timing` line of stage `decode_in_generate`, in place of `decode`, since the decode runs inside the
  generate stage. `decode_ms_total` counts either kind. Before, the instrument was skipped for every such read.
- In a build with LiteRT (the `litert` feature), VoxCPM2's audio decoder can run on LiteRT: give its stateful export
  (`scripts/litert/voxcpm_vae_export.py`) as `--codec-litert`, and `--codec-runtime` takes `litert-cpu`,
  `litert-gpu` or `litert-gpu-fp16` as for Qwen3-TTS. Unset, it tries the GPU runtimes, then ggml. A LiteRT decoder
  must decode three fixed blocks within 1e-2 of the ggml decoder before it is used, and the engine's `backend` names
  the runtime it chose. Without `--codec-litert` nothing changes.
- VoxCPM2's flow head can run on LiteRT too: give its export (`scripts/litert/voxcpm_flow_export.py`) as `--file
  flow_litert=PATH`, and it follows `--codec-runtime` as the decoder does. It must answer fixed inputs within 2e-2
  of the ggml flow head, for one row and four, before it is used, and the engine's `backend` names it
  (`+flow-litert-cpu`). Without the file nothing changes.
- On the CPU, VoxCPM's LiteRT decoder and flow head keep their packed weights under the cache root's `litert/`
  (`load.cache_dir`), as Qwen3-TTS's decoder does, so a later load maps them instead of packing them again. The
  LiteRT decoder now takes the thread count the ggml decoder would take beside generation, so the two no longer ask
  for more CPUs than the process has. The samples are unchanged.

## v1.0.14 (2026-12-19)

The reader shows the duration after Speak, Render and Save. You can seek to a position before pressing Play.

The Flutter Android reader now uses a persistent release signing key. **Back up local data before uninstalling** a debug-signed build (including v1.0.13 and earlier). Android cannot install the new signature over it. Subsequent releases use the same certificate. See [Android signing](https://github.com/dandelion-love/ggtts/blob/v1.0.14/docs/android/signing.md).

The Android demo now lists model engines even when the schema fields change order.

### Measured speed

All 12 Fold3 functional checks passed. The 15, 20 and 25 character reads missed their speed targets. The maintainer waived those misses and the Fold5 and Tab S9 benchmarks for this release. See the [results and exception](https://github.com/dandelion-love/ggtts/releases/download/v1.0.14/benchmark-waiver.md).

### Live reads planned from a step cost the engine supplies

- `--stream-unit auto` (`render.stream_unit`) leaves the choice between `chunk` and `frame` to the planner. It hands
  a read's first chunk to the output as it is made only when the engine's cost model predicts no silence longer than
  `render.max_gap_s`; otherwise the read is planned in chunks, as before. The default stays `chunk`.
- The cost model a live read is planned against is stated per generation step, and an engine computes it from its
  load. It gains a decode cost for a decoder that shares the processor with generation.
- Qwen3-TTS reads are planned exactly as before. An engine that declares no cost model still gets the balanced plan.
- For code that builds a `StreamRate`: `edge_frames`, `frames_per_char` and `frame_s` are now `edge_steps`,
  `steps_per_char` and `step_audio_s`, `frames()` is `steps()`, and there is a new field, `decode_s_per_audio_s`.

### Model files by role, and device profiles per engine

- Each engine's registry row names the files it is loaded from by role, and which are optional. The loader,
  `ggtts-render` and the bindings resolve paths and released files against those roles, and the options schema
  states them (`x-ggtts-engines.files`). `docs/model-downloads.md` lists the roles per engine.
- `--file ROLE=PATH` (`load.file`, repeatable) gives a file whose role has no option of its own. `--model`,
  `--codec` and `--voice`, and the C library's positional files, give an engine's first three roles in order, as
  before.
- A required file that is missing is refused naming its role and the engine's roles: `the kitten-tts-2 engine
  needs its voice file (--voice), ...; its files are: model, codec, voice`. This replaces `the kitten-tts-2 engine
  needs --voice, ...`.
- Device profiles (`load.profile`) are held per engine. A profile named for an engine that has none is refused
  with `the <engine> engine has no device profiles (they are measured for qwen3-tts)`. The latent test engine no
  longer takes Qwen3-TTS's profiles.
- Loading Qwen3-TTS or Kitten-TTS 2, by path or by released name, resolves the same files and settings as before.

### Timing reports and traces for any engine

- `--timing-version 3` (`observe.timing_version`) writes the timing report as `ggtts-timing/3`: `components` is a
  list of the parts the engine declares, each with its name, time and call count, and the batch groups move to
  `component_batches`. `ggtts-timing/2` stays the default for Qwen3-TTS and Kitten-TTS 2, with the same fields and
  values as before. `docs/timing-and-logging.md` lists each reader and the version it reads.
- Timing reports and trace headers gain `units`: the kind of unit the engine generates and what one frame is in
  seconds of audio, the unit of every frame count.
- A trace `timing` line's `stage` may be any component name an engine declares. A `step` line of an engine of
  latent frames carries `norm` and no `token`. Both are additions within `ggtts-trace/3`; traces written before
  still read and replay.
- `--codes FILE` on an engine of latent frames writes `ggtts-units/1` lines (`docs/codes.md`). On Qwen3-TTS and
  Kitten-TTS 2 the file is unchanged.

### Flow solver settings

- `load.flow_steps` (`--flow-steps`) and `load.flow_guidance` (`--flow-guidance`) set the solver steps and the
  guidance scale of an engine that makes audio by a flow-matching solve. No model engine in this release has one,
  so both are refused on Qwen3-TTS and Kitten-TTS 2; the options are in place for an engine that does.
- The capability statement gains `flow`: the range of each on such an engine, `null` otherwise.

### Cap a draw in seconds of audio

- `load.max_audio_s` (`--max-audio-s`) caps one chunk's draw in seconds of audio, on any engine that caps a draw's
  length. `load.max_frames` keeps its meaning and its default; giving both is refused.
- An option an engine does not take is still refused under the same key. The messages for the sampler settings, frame
  cap, language and codec runtime now name the group the option belongs to and the engines that take it, for example
  `load.top_k: the kitten-tts-2 engine does not take the token sampling settings (supported only by the qwen3-tts
  engine)`.
- The engine's capability statement gains `keys`, the groups of settings it takes. `sampler` stays.

## v1.0.13 (2026-12-18)

### Android reader fixes

- **EPUB playback** — Speak and Render now start with the selected chapter only. Turn on **Read to end of book** to continue through later chapters. Opening another book resets this choice. Whole-book export is unchanged. A single long chapter can still take time to start.
- **Reference voices** — Selecting **Use** now keeps the model files open for the next read. This fixes an “Illegal seek” failure caused by closing those files too early. Storage providers still need to support seeking.
- **Model reuse** — Choose **Use existing folder** to check files already in a folder, including after a reinstall. The reader reuses matching, seekable files and fetches only what is missing or fails verification.
- **Licences** — Open **Settings → Licences** or the reader’s information screen to view app and third-party notices offline and find model licence information.

**Before upgrading** — Android builds use a debug signing key that can change between releases ([#1064](https://github.com/dandelion-love/ggtts/issues/1064)). If Android rejects an update, back up any recordings, voices and other local data you want to keep before uninstalling. Uninstalling removes app data.

**Testing limits** — Device checks were waived for this release. There are no new device benchmarks or measured time-to-first-sound improvements. See [release tracking](https://github.com/dandelion-love/ggtts/issues/1180).

## v1.0.12 (2026-12-18)

### Use a local voice in the Android reader

The Flutter Android release includes the Qwen reference encoder. Open **Voice → Add or manage voices…** and record the guided sentence or import a clip. Use a single speaker who has given permission, ideally in a quiet room for 5–10 seconds. Check the transcript against the recording, name the voice and save it. Tap **Use** to prepare and select it for the current session. Saving alone leaves the active voice unchanged. Return to the model voice from the picker.

Preparation runs on the device. The APK includes about 166 MiB of encoder weights before compression. The reading model is still required. Reference voices can take longer to start because the reader waits for sentence boundaries. See the [voice guide](https://github.com/dandelion-love/ggtts/blob/v1.0.12/apps/flutter/tool/icl/README.md) and the [journey catalog](https://github.com/dandelion-love/ggtts/blob/v1.0.12/docs/journeys/README.md).

### Choose how to read

- **Speak** starts playback while the reader generates speech. **Render** generates a new recording silently, without waiting for the playback device. Press Play when you are ready.
- **Speak** can reuse the newest matching recording, including one you have saved. The text, voice, model and generation settings must match. Choose **Render** for a fresh take.
- After either mode completes, use Play, Pause, the seek bar and Restart on the completed file. Replaying it does not run the model again. Stopping a new render discards unfinished audio.
- The reader shows progress without the old animated chunk graph. Advanced retains the selectable timing chart. The player shows time in the saved file. It does not claim exact character alignment.
- The [Tab S9 playback check and screenshots](https://github.com/dandelion-love/ggtts/tree/v1.0.12/docs/android/data/playback-tabs9-v1.0.12) cover an instrumented development build. Silent generation took less time in three matched examples. The sample is too small for a general speed claim.

### Display language

English is the default. Choose **繁體中文（香港）** in Settings to use Traditional Chinese. This changes the interface independently of the text, speech language and voice. [See the Tab S9 language switch and playback test](https://github.com/dandelion-love/ggtts/tree/v1.0.12/docs/android/data/language-tabs9-v1.0.12). The [English](https://github.com/dandelion-love/ggtts/blob/v1.0.12/apps/flutter/lib/l10n/app_en.arb) and [Hong Kong](https://github.com/dandelion-love/ggtts/blob/v1.0.12/apps/flutter/lib/l10n/app_zh_Hant_HK.arb) messages are standard Flutter ARB resources.

### Android installation

The Flutter APK still uses a debug signing certificate. Preserve your saved reads and settings before replacing an older installation. Android may refuse an in-place update when certificates differ. See [signing compatibility](https://github.com/dandelion-love/ggtts/issues/1064).

### Measured speed

These measurements come from earlier candidate builds, before the voice cloning and saved replay changes. All 24 scored passages completed on each reference device after cooldown and warm-up. The earlier Fold5 gate missed five speed comparisons against v1.0.9. Device checks were waived for the final release. These figures do not measure cloned voices. [Gate details](https://github.com/dandelion-love/ggtts/issues/1110).

- **unfolded Galaxy Z Fold5.** Estimated retained start median 7.83 s, worst 16.19 s across 24/24. Largest modeled delivery shortage 928 ms across 24/24. Aggregate retained RTF 0.819 (v1.0.11 reference 0.838).
- **Galaxy Tab S9.** Estimated retained start median 6.49 s, worst 9.94 s across 24/24. Largest modeled delivery shortage 140 ms across 24/24. Aggregate retained RTF 0.682 (v1.0.11 reference 0.682).

The reported retained onset and shortages are timeline estimates. No acoustic measurements were taken.

[Fold5 JSON](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.12/benchmark-fold5.json) · [Tab S9 JSON](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.12/benchmark-tabs9.json) · [Screenshots](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.12/benchmark-screens.zip) · [Offline timing replay](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.12/timing-replay.zip) · [Reference guide and verification](https://github.com/dandelion-love/ggtts/blob/v1.0.12/benchmarks/releases/v1.0.12/README.md)

## v1.0.11 (2026-12-17)

### Added

- **Recognize ggtts by the 粵 icon.** The Android reader uses the same
  Cantonese launcher mark as the demo and appears as ggtts.
  [Launcher evidence](https://github.com/dandelion-love/ggtts/pull/1065).
- **See how a read is progressing.** The reader shows planned pieces and,
  when the renderer supplies enough information, an estimate for the end of
  generation. Speak and Stop stay in the playback controls. The startup
  status clears at the first software handoff, so playback progress can take
  over while generation continues.
- **Inspect the timing of a selected piece.** Playback diagnostics show the
  planned text span, generation boundaries, decode, ordered delivery and
  intentional holds where recorded. Android output observations distinguish
  accepted and written frames and report a valid track cursor when available.
  Missing timing stays unknown. A track cursor alone leaves speaker
  presentation unknown. The downloadable offline replay uses the same
  timing calculation and piece identifiers.

### Changed

- **The Android reader follows the system theme.** The Material reader
  separates text, model and playback controls. On the unfolded Fold5 and
  Tab S9, the compact and expanded chart layouts provide access to progress
  and Advanced diagnostics. Core controls have accessible labels and support
  large text. [Reader captures](https://github.com/dandelion-love/ggtts/tree/70d39be2/docs/images/reader-theme-evidence).
- **Stop preserves a requested stop during adaptive output.** The reader
  distinguishes a clean Stop for that read from an unexpected output
  interruption. [Tab S9 verification](https://github.com/dandelion-love/ggtts/issues/1079#issuecomment-7765737082).

- **The reader labels which generation RTF it shows.** Audio delivery timing
  divides total generation wait by delivered audio for the measured read.
  Adaptive buffering shows “slowest of last 3 windows” beside its recent
  generation RTF. Lower is faster for both.
  [Galaxy Tab S9 reader screenshot](https://github.com/dandelion-love/ggtts/blob/main/docs/android/data/adaptive-story-2026-12-16-tabs9/tabs9-release859.png) ·
  [Build and read receipt](https://github.com/dandelion-love/ggtts/blob/main/docs/android/data/adaptive-story-2026-12-16-tabs9/README.md#release-mode-reader-capture).

- **Android APK update compatibility.** The Flutter APK still uses debug signing.
  The published v1.0.10 APK and the local test APK have different signing
  certificates, so an in-place update is not guaranteed. Compare the installed
  and candidate signing certificates and preserve app data before considering
  replacement. [Signing compatibility tracking](https://github.com/dandelion-love/ggtts/issues/1064).

- Recording a device baseline now rejects incomplete size ladders. Two earlier
  short runs used local `FLOW_SIZES` and `FLOW_RENDER` filters and `renderFlags`
  to restrict the ladder to sizes 15–30 and toggle `render.live_plan`. The
  [cold-run comparison](benchmarks/calibration/fold5-30.md) keeps the active
  performance limits unchanged.

### Measured speed

Both devices completed the 24-passage reference profile after cooling and a warm-up. The values describe these reference runs. In separate repeated resident tests of v1.0.10 and earlier integrated build a01873f0, the paired medians in completed comparisons fell within the measured same-build variation. The interrupted Tab S9 visible comparison was inconclusive. [Resident controls](https://github.com/dandelion-love/ggtts/pull/1081).

- **Galaxy Z Fold5 (unfolded).** Estimated retained start median 7.90 s, worst 15.91 s across 24/24. Largest modeled delivery shortage 1,014 ms on hk-100-b. Aggregate retained RTF 0.838 (v1.0.10 reference 0.828).
- **Galaxy Tab S9.** Estimated retained start median 6.58 s, worst 9.54 s across 24/24. Largest modeled delivery shortage 135 ms across 24/24. Aggregate retained RTF 0.682 (v1.0.10 reference 0.703).

Retained onset and delivery shortages are software estimates. Speaker presentation remains unknown.

[Fold5 JSON](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.11/benchmark-fold5.json) · [Tab S9 JSON](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.11/benchmark-tabs9.json) · [Screenshots](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.11/benchmark-screens.zip) · [Offline timing replay](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.11/timing-replay.zip) · [Reference guide and verification](https://github.com/dandelion-love/ggtts/blob/v1.0.11/benchmarks/releases/v1.0.11/README.md)

## v1.0.10 (2026-12-13)

### Added

- **See why a read paused.** Open Advanced sound controls and turn on Playback diagnostics before a read, or reopen a saved live benchmark result. Select a piece to see which passage it covers, when audio arrived and how much playable audio remained. The chart identifies the voice, decoder and source when recorded. The timing trace carries counts and events. It excludes reader text and audio.
- **Replay the benchmark offline.** Download the [timing bundle](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.10/timing-replay.zip), extract it and open `timing-replay-replayed/index.html`. Select a device and passage to compare the chart with its table and JSON. The [guide](https://github.com/dandelion-love/ggtts/blob/v1.0.10/benchmarks/releases/v1.0.10/README.md) includes the verification command. No phone or model is needed.
- **C ABI 20** adds `ggtts_render_opts_timing_cancellable` for versioned timing events alongside the existing PCM callback. See the [binding notes](https://github.com/dandelion-love/ggtts/blob/v1.0.10/docs/bindings/c.md).

### Measured speed

Playback defaults are unchanged. [Six comparison runs](https://github.com/dandelion-love/ggtts/blob/v1.0.10/benchmarks/releases/v1.0.10/policy-comparison.md) showed that favoring earlier starts also introduced waits above 800 ms on both devices.

On the default 24-passage profile the Galaxy Z Fold5 reached its first retained audio sample in an estimated 8.00 s at the median and 16.20 s at worst. The Galaxy Tab S9 took 6.64 s and 10.88 s respectively. These are software estimates. Speaker timing remains unknown.

- **Fold5** recorded estimated shortages of 1,130 ms on `hk-015-c` and 854 ms on `hk-100-b`. The benchmark completed. The separate fresh-install short read failed its speed comparison at RTF 1.37 against 1.09 for v1.0.9.
- **Tab S9** recorded a 229 ms estimated shortage on `hk-100-b`. It has no stored per-read speed baseline. Both devices exceeded 10 s on `hk-030-b`.

[Fold5 JSON](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.10/benchmark-fold5.json) · [Tab S9 JSON](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.10/benchmark-tabs9.json) · [Screenshots](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.10/benchmark-screens.zip) · [Manifest](https://github.com/dandelion-love/ggtts/blob/v1.0.10/benchmarks/releases/v1.0.10/timing-replay/manifest.json) · [Overview](https://github.com/dandelion-love/ggtts/blob/v1.0.10/benchmarks/releases/v1.0.10/timing-replay-replayed/index.html) · [Fold5 chart](https://github.com/dandelion-love/ggtts/blob/v1.0.10/benchmarks/releases/v1.0.10/timing-replay-replayed/reads/fold5/reference-1/hk-100-b.svg) · [Tab S9 chart](https://github.com/dandelion-love/ggtts/blob/v1.0.10/benchmarks/releases/v1.0.10/timing-replay-replayed/reads/tabs9/reference-1/hk-100-b.svg)

## v1.0.9 (2026-12-12)

### Added

- **A live-read benchmark profile in the app** ([#1017](https://github.com/dandelion-love/ggtts/issues/1017)). **Live-read profile** in the Benchmark dialog reads the 24 texts of the clip-size fixture, 15 to 240 characters, once each after a warm-up, with the default model, voice and settings. Its details view shows the profile name, the device, the temperature and thermal status at the start and end, and per size the silence after first audio (longest gap and total, median and worst), the median RTF and first audio, then every read. The profile is a versioned data file (`apps/flutter/assets/benchmark/live-read-1.json`) that `device_flows.py` also reads and checks against the fixture, and each release keeps its reference phones' results under `benchmarks/releases/<version>/` and on the GitHub release ([docs/app-benchmark.md](docs/app-benchmark.md#the-live-read-profile)).

### Changed

- **A live read's plan now allows for the phone running slower as each chunk grows** ([#1022](https://github.com/dandelion-love/ggtts/issues/1022)). On a Galaxy Z Fold5 the planner predicted pieces 8% early on average, and later pieces of a read later still, so plans it judged gap-free paused: about 2.9 s on one 60-character text, 1.2 to 1.8 s on 100-character ones, and first audio at 12.3 s on another 60-character text. The cost model now charges each batched step for the context its rows have built up, its batched step costs are refitted to the Fold5's own live reads (held out a third of the texts at a time: within 8 to 12% per piece, median), and a plan is also checked with each later piece a fifth of its own generation time late, with the holds at punctuation allowing for it. That margin was chosen on two cold runs of one phone; on held-out data it covered 78 to 97% of later pieces. The one-row step is unchanged. Predicted effect:
  - **Size ladder (24 texts, 15 to 240 characters):** 14 change plan, none predicts a gap over 0.8 s, and first audio stays within 10 s (at most 9.9 s). It moves by −2.2 to +2.3 s per text, for example 3.4 s to 5.0 s on one 15-character text and 6.6 s to 8.6 s on a 240-character one.
  - **Story ladder:** reads start later, because the holds now cover the margin. Start hold and first audio go from 0.6 s and 5.2 s to 2.6 s and 7.1 s at 59 characters, from 0.9 s and 5.5 s to 5.3 s and 9.7 s at 95, from 0.9 s and 5.5 s to 2.5 s and 7.0 s at 154, and from 0 and 3.7 s to 1.6 s and 5.1 s on the whole 238-character story.
  - *Phone evidence comes after the merge.* Offline rendering and export are unchanged.
- **A live read is now planned in a fixed order: no long silence, then the lowest RTF, then the earliest start** ([#1003](https://github.com/dandelion-love/ggtts/issues/1003)). The live plan no longer weighs first audio against silence. It keeps only plans with no gap mid-read longer than `render.max_gap_s` (0.8 s), both at the predicted speed and with steps 1.4 times slower. Among those that start within `render.max_first_audio_s` (10 s), it takes the lowest predicted RTF, treating plans within `render.rtf_tie` (5%) as tied, and then the earliest first audio. Flags: `--max-gap-s`, `--max-first-audio-s`, `--rtf-tie`. Why this order and these defaults: `docs/android/knowledge/research/live-playback-ux.md`. They are provisional until a listening test on the device. Predicted effect by size, on the 24 texts of the size ladder and the story ladder:
  - **15 and 20 characters:** five of six texts that drew their first chunks alone now draw every chunk in one pass. First audio is 1.1 to 1.4 s later (for example 5.2 s to 6.7 s at 20) and RTF is 0.19 to 0.39 lower. *No phone evidence yet.*
  - **25 and 30 characters:** every text draws all its chunks in one pass; on three of six that is a change, with first audio 1.8 to 2.0 s later and RTF 0.31 to 0.57 lower. *Phone evidence:* on a Galaxy Z Fold5 (cold A/B, nine reads a size) one pass gave RTF 0.83 and 0.96 at 25 and 30 characters, against 1.14 and 1.11 with the first chunk drawn alone, for first audio 5.6 s against 4.8 s and 8.6 s against 5.8 s, with no gap either way.
  - **60 and 100 characters:** five of six texts change. First audio is 1.9 to 4.3 s later, up to 9.9 s, and RTF is 0.12 to 0.49 lower. *No phone evidence yet.*
  - **150 and 240 characters, and the story ladder (15 to 238 characters):** first audio is unchanged except on one 240-character text, which starts 3.3 s later (9.9 s) at RTF 0.50 against 0.59. Two story reads keep their start and render faster (95 characters: RTF 0.65 to 0.58; 238: 0.51 to 0.49). No gap at any size. *No phone evidence yet.*
  - Offline rendering and export are unchanged.
- **A read you listen to as it is made now uses the live plan with holds at punctuation by default** ([#1003](https://github.com/dandelion-love/ggtts/issues/1003)). `render.live_plan` is on unless set false, and `--no-live-plan` turns it off; `render.pause_holds` no longer needs it set. On a Galaxy Z Fold5, over the 24 texts of the size ladder, the median silence after first audio fell from 7 to 13 s to 0 to 3.2 s on reads of 100 characters and more, and from 1.0 s to 0.4 s at 60. First audio up to 30 characters stayed within about 1 s of the balanced plan. Some 100 and 240-character reads still pause for 3 to 6.6 s. Offline rendering and export (files, FLAC, books) are unchanged.

  Measured on the Fold5 at d591bc74, medians of three reads per size, in seconds (holds are audio, not counted as silence; "heard" adds the hold before first audio):

  | size | balanced: first audio | balanced: silence per read, total, median [max] | live+holds: first audio (heard) | live+holds: silence per read, total, median [max] | holds |
  |---|---|---|---|---|---|
  | 15 | 3.3 | 0.29 [0.79] | 3.2 (3.2) | 0.99 [1.12] | 0.23 |
  | 20 | 7.7 | 0 [0] | 5.2 (5.2) | 0 [0] | 0 |
  | 25 | 5.2 | 0 [0] | 6.2 (6.2) | 0 [0] | 0 |
  | 30 | 8.1 | 0 [0] | 7.2 (7.4) | 0 [0.29] | 0.37 |
  | 60 | 4.8 | 0.99 [3.47] | 5.0 (5.2) | 0.40 [0.55] | 0.44 |
  | 100 | 6.7 | 7.20 [7.68] | 5.1 (6.3) | 3.22 [6.58] | 0.80 |
  | 150 | 3.9 | 13.04 [14.97] | 6.1 (8.2) | 0.04 [0.41] | 0.40 |
  | 240 | 11.4 | 13.23 [15.99] | 8.6 (9.8) | 3.22 [6.55] | 0.80 |

- **The device gate holds each short ladder size to its own RTF bar, set from cold runs, and the Galaxy Z Fold5 baseline is re-recorded with the live plan on** ([#991](https://github.com/dandelion-love/ggtts/issues/991)). The single 1.15 bar for reads under 20 characters was set on the old story-cut ladder, whose short texts read faster; on the clip-size fixture every build read 15 to 30 characters above it. Each size under 60 characters now has its own bar in `SHORT_RTF_BARS`, set on a Fold5 at 7c65495c from three cold runs (battery and processor at 33 C or below at the start), one with the live plan off and two with it on. A bar is the median of the size's nine cold reads plus the run-to-run spread, the largest minus the smallest of the three runs' medians. From 60 characters up the bar stays RTF 1.0.

  | size | cold median | run medians (off, on, on) | spread | bar |
  |---|---|---|---|---|
  | 15 | 1.29 | 1.39, 1.24, 1.29 | 0.15 | 1.44 |
  | 20 | 1.18 | 1.28, 1.15, 1.14 | 0.14 | 1.32 |
  | 25 | 1.00 | 0.94, 1.12, 1.16 | 0.22 | 1.22 |
  | 30 | 1.13 | 1.12, 1.13, 1.45 | 0.33 | 1.46 |

  `apps/flutter/tool/device_baselines.json` now holds cold runs at 7c65495c for the size ladder, the UI benchmark, replay and the ggml decoder voice, so the next release is compared with the live plan's later first audio rather than the balanced plan's (UI benchmark 3.1 to 5.2 s, a rendered replay 2.8 to 5.0 s, the ggml voice 15.0 to 16.8 s). The other flows keep v1.0.8's numbers, and the entry's new `sources` says which release each flow comes from. `device_flows.py --record-baseline` takes several reports of one phone and commit, and replaces only the flows they ran, so each flow can be measured cold. The size ladder is now compared with its baseline per size, by the median of the size's reads against the median of the same texts' baseline reads, instead of read by read. One shuffled read varies by more than the 15% allowance between cold runs: a second cold run of the same commit failed one read by 0.01 against the per-read comparison and passes per size. The per-read numbers stay in the report.
- **A live read holds unavoidable silence at its punctuation instead of stopping mid-piece, and its cost model is refitted to whole-frame phone timings** ([#1003](https://github.com/dandelion-love/ggtts/issues/1003)). With `render.live_plan` on, one scheduler now chooses both where a read is cut (still only at real clause marks) and how long to hold at each mark between its chunks: up to about 0.4 s at a comma and 0.8 s at a full stop, on top of the usual pause. What the marks cannot absorb waits before first audio, never as a gap inside a piece, and the holds are planned again as each piece arrives. `render.pause_holds` (`--no-pause-holds`) turns the holds off; it is on wherever the live plan is. Plans are scored at the expected rate and at 1.4 times slower steps, so a plan that is only just on time loses to one with slack, and v1.0.8's balanced plan is always one of the candidates. A chunk drawn alone is now costed at 85 ms a frame (the whole frame on a Galaxy Z Fold5, not the talker step alone), which predicts v1.0.8's measured first audio within 0.7 s on all eight ladder sizes. Offline rendering and export (files, FLAC, books) are unchanged: they never hold, and their output is the same samples. With the live plan off (the default until the entry above), the batched scheduler also keeps v1.0.8's rule for drawing the opener alone.
- **The Flutter app shows a read as one chart instead of a progress bar and a piece list** ([#1005](https://github.com/dandelion-love/ggtts/issues/1005)). During a read, the indeterminate bar is gone. In its place is a small chart with time across and seconds of audio up. A light band is the audio generated so far and a solid band is the audio played, so the gap between them is the audio ready ahead. Orange marks a wait, where playback ran out of audio, and a marked band is a planned pause (for holds at punctuation, once playback carries them). Every piece is a tick, and the chart scales to fit the whole read, so a long read never needs scrolling. Between pieces, the playhead and the generation front move with the clock instead of jumping on each callback. Tap the chart to open it full screen with a legend and every piece listed. Under Details, the panel keeps the RTF summary (same text and key) and the help, and shows the latest piece's frequency samples. A model download keeps its determinate bar. Playback on the chart is estimated from delivery times, not measured at the device.
- **The device gate's size ladder reads 24 texts and measures the silence a listener hears** ([#991](https://github.com/dandelion-love/ggtts/issues/991)). The `size-ladder` flow now reads every text of `crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`, three at each of 15, 20, 25, 30, 60, 100, 150 and 240 characters, in an order shuffled per run. It used to read one cut of one story per size. Each size is judged by the median of its three reads, reported as median [range] with first audio, and a report whose ladder comes from one source text is refused. `device_flows.py` captures the engine's log during the run and records, for every read, each silence after first audio (every gap, not only the first), the chunk plan, and the step times per spoken frame (talker step, code predictor, decode). The engine's `read done` log event now carries those step times on every front end. A size whose median silence is over 1 s is a gap problem. For now it is reported and does not fail the gate, because v1.0.8's default plans leave 4 to 20 s gaps on reads of 59 characters and more; setting `GAPS_BLOCK = True` in `device_flows.py` makes it blocking. Old `size N` baseline reads no longer match a ladder read, so the ladder has no baseline until the next device run is recorded; the story flows keep the comparison with v1.0.8.
- **`render.live_plan` (`--live-plan`) plans a read you listen to as it is made against a cost model; it is off by default** ([#672](https://github.com/dandelion-love/ggtts/issues/672), [#996](https://github.com/dandelion-love/ggtts/issues/996)). By default a read handed to a playback sink (the app's reader, a binding's piece callback, `--stream`) keeps the balanced plan, as in v1.0.8. With the option on, it is planned against the engine's cost model instead (`docs/android/knowledge/research/cost-model.md`): each piece is sized so it is predicted to arrive before the queued audio runs out, and the first few chunks may be drawn alone. Pieces still break only at real clause marks. With `render.chunk_ceiling` set, the ceiling is then the most a chunk may hold. A read written to a file or exported as a book ignores the option. It is off because on a Galaxy Z Fold5 it lost to the balanced plan. First audio came after 6.4 to 11.5 s against 2.5 to 4.8 s, RTF was worse from 19 characters up, and 95 to 238-character reads still went silent for 4 to 6 s. The cost model priced a chunk drawn alone at 61 ms a frame, and the phone takes about 85 to 117 ms. The one clear gain was a read with a chunk ceiling of 120: first audio after 6.7 s instead of 59 s. Qwen3-TTS now runs a batch of one request on a graph of one row rather than four padded rows; on the tiny real-model fixture its codes are the same either way, and the default plan never sends one.
- **The Galaxy Z Fold5 speed baseline is v1.0.8's** ([#971](https://github.com/dandelion-love/ggtts/issues/971)). `apps/flutter/tool/device_baselines.json` now holds the v1.0.8 release-gate run at 72b5da87, recorded with `device_flows.py --record-baseline`, so the next release is compared with v1.0.8 rather than v1.0.7. It replaces v1.0.7's `stop-and-speak-again / speak again` figure (RTF 0.67, first audio 2.4 s), which was not comparable: on v1.0.7 that read re-read the whole story instead of the new line, a typing bug fixed in [#982](https://github.com/dandelion-love/ggtts/issues/982). v1.0.8 read it at RTF 1.04 with first audio 4.4 s. The baseline also gains the six `size-ladder` reads. It has no `fresh-install` read, because that stage was not run for v1.0.8, so the next gate lists that read as having no baseline. The release gate's tests now compare against a frozen copy of the v1.0.7 baseline (`scripts/tests/fixtures/device_baselines_v1.0.7.json`), so re-recording the committed baseline no longer changes them; a test still checks that the committed file is seeded and holds only numbers.
- **`device_flows.py --cool-to C` measures every flow on a cool phone** ([#1013](https://github.com/dandelion-love/ggtts/issues/1013)). Before each flow the runner rests the phone at least two minutes, then until its battery and processor read C or below (40 minutes at most), and the report lists each wait with its temperatures. All flows still run in one report, so the release gate can take it. On a Galaxy Z Fold5 the processor climbs from 33 C to about 51 C over a full run, and the flows that ran late read up to 0.9 RTF and 4 s of first audio slower than the same flows run cold.

### Fixed

- **`batch_bench --rows 1` runs again** ([#672](https://github.com/dandelion-love/ggtts/issues/672)). The example's batch arm sent all four chunks in one call, and a graph of one row takes one chunk, so `--rows 1` stopped with "a batch takes 1 to 1 chunks in 1 rows… not 4". The batch arm now draws the chunks in groups of `--rows`. With `--rows 1` it times each chunk alone on a one-row graph against the same chunk through `Talker::generate`, which is how a live read draws its first chunks. `--rows 4` is unchanged. On a desktop CPU (q8_0, 4 talker threads, 2 predictor threads, 3 runs of 5 rounds) the one-row graph took 1.2-1.6% longer per frame than `Talker::generate`.

### Measured speed

Galaxy Z Fold5, default 1.7B model (4-bit talker), the app's default settings, with the live plan and holds at punctuation on. RTF is generation time over the audio produced, with the model already loaded; below 1 is faster than real time. First audio is the time from Speak to the first piece handed to playback. All figures are from the release-gate device report at rc `a6a27786`: one cold run of every flow (`device_flows.py --fresh --cool-to 33`, battery and processor at 33 C or below before each flow).

**Size ladder** (24 texts of `crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`, three per size, medians), against the cold run at rc `7c65495c`, before the live plan was the default:

| Size (characters) | RTF, median [range] | First audio, median | At 7c65495c: RTF, first audio | Silence after first audio, median [worst] |
|---|---|---|---|---|
| 15 | 1.09 [0.87–1.23] | 3.6 s | 1.29, 3.1 s | 0 [0.44 s] |
| 20 | 1.07 [0.93–1.09] | 5.9 s | 1.14, 5.1 s | 0 [0] |
| 25 | 0.79 [0.77–0.94] | 5.3 s | 1.16, 5.0 s | 0 [0] |
| 30 | 0.99 [0.89–1.05] | 8.9 s | 1.45, 6.0 s | 0 [0] |
| 60 | 0.62 [0.58–0.73] | 7.9 s | 0.93, 5.3 s | 0 [0] |
| 100 | 0.48 [0.46–0.62] | 6.7 s | 0.66, 5.2 s | 0 [0.48 s] |
| 150 | 0.59 [0.58–0.65] | 7.5 s | 0.64, 6.5 s | 0 [0] |
| 240 | 0.64 [0.55–0.65] | 6.9 s | 0.73, 7.8 s | 0 [0] |

Every size is under its RTF bar, and no read paused for more than 0.8 s after first audio. The price is a later start: **first audio rises 1.5 to 2.9 s at 30 to 100 characters** (median +2.9 s at 30: 6.0 to 8.9 s; +2.6 s at 60: 5.3 to 7.9 s; +1.5 s at 100: 5.2 to 6.7 s; single reads up to 9.2 s, except hk-030-b at 10.2 s), because the plan now holds back enough audio to play without stopping. **One 30-character text, hk-030-b, starts past 10 s on the Fold5** (10.2 s in this run and 11.1 s in the reference run). Where the planner still mispredicts the phone on hk-030-b, hk-060-c and hk-100-b is [#1026](https://github.com/dandelion-love/ggtts/issues/1026).

**Every other device flow** against v1.0.8, same phone (v1.0.8: release-gate report at rc `72b5da87`):

| Flow / read | v1.0.8 RTF, first audio | v1.0.9 RTF, first audio |
|---|---|---|
| short line (15 characters) | 1.04, 4.8 s | 1.02, 4.2 s |
| fresh install, then the short line | not measured | 1.07, 4.7 s |
| UI benchmark passage (97 characters), median | 0.59, 3.1 s | 0.49, 5.0 s |
| story start (154 characters) | 0.59, 4.0 s | 0.55, 4.1 s |
| whole story (238 characters) | 0.55, 2.3 s | 0.46, 3.1 s |
| long chunks (chunk ceiling 120) | 0.89, 59.2 s | 0.54, 5.4 s |
| replay: story start rendered / rendered again | 0.51 / 0.47, 2.8 / 2.4 s | 0.57 / 0.56, 4.3 / 3.9 s |
| replay: spoken again from saved audio | first audio 0.3 s | first audio 0.3 s |
| voice `hk_voice_777` on the ggml decoder | 2.95, 15.0 s | 2.68, 17.9 s |
| EPUB chapter start (stopped) | 0.90, 6.1 s | 0.69, 5.2 s |
| stop and speak again: the stopped read | 1.19, 2.2 s | 1.23, 3.1 s |
| stop and speak again: speak again | 1.04, 4.4 s | 0.99, 4.1 s |

**Known issue: the ggml decoder voice starts late and pauses.** That optional path runs slower than real time (RTF 2.7), so a live read of it waits 15 to 18 s for first audio and then stops for about 18 s mid-read. Its first audio also varies from run to run: the same code gave 15.2 s at rc `e080855d` and 17.9 s at rc `a6a27786`, a 2.7 s spread, against 15.0 s in v1.0.8. Buffering the whole read when the plan predicts RTF above 1 is [#1027](https://github.com/dandelion-love/ggtts/issues/1027). The default voices and decoder are not affected.

**Reference results.** The live-read benchmark profile (`live-read-1`), run cold on a Galaxy Z Fold5 and a Galaxy Tab S9 from a fresh install, is in the repository: [benchmark-fold5.json](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.9/benchmark-fold5.json), [benchmark-tabs9.json](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.9/benchmark-tabs9.json) and the details-view screenshots in [benchmark-screens.zip](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.0.9/benchmark-screens.zip). Median RTF by size, 15 to 240 characters: Fold5 1.09, 1.12, 0.85, 1.02, 0.62, 0.50, 0.71, 0.51; Tab S9 0.94, 0.95, 0.71, 0.85, 0.56, 0.45, 0.57, 0.46. No read on either device paused for more than 0.45 s after first audio.

**Release gate.** CPU (fmt, clippy, build and test, from CI on `a6a27786`) and the Qwen GPU stage passed. Kitten's GPU stage is incomplete, as in earlier releases. Every device flow ran on a clean build of `a6a27786`, and the device stage is recorded as waived for one read: without the waiver it fails only on the ggml decoder voice's first audio, 17.9 s against the 15.2 s baseline (allowed +1.5 s). The code is identical to the baselined run at `e080855d`, which gave 15.2 s for the same read (a 2.7 s spread), and every default-path read passed. The allowance for that read is to be revisited with [#1027](https://github.com/dandelion-love/ggtts/issues/1027).

**Method.** App: the `uiflows` device-flows test build from rc `a6a27786` (Dart in debug mode, native code in release mode, `libggtts_ffi.so` built from rc `a0516dbe`; the commits after it change only a fitting script and the device baselines), decoder `litert-gpu-fp16`, scheduler `batched`. The ladder's texts run in an order shuffled per run. The CI test flake seen on this rc (a temporary-directory cleanup race in a UI test, not a product change) is [#1028](https://github.com/dandelion-love/ggtts/issues/1028).

## v1.0.8 (2026-12-10)

### Changed

- **The release gate holds reads under 20 characters to RTF 1.15** ([#971](https://github.com/dandelion-love/ggtts/issues/971)). A `size-ladder` read of 15 to 19 characters now fails at RTF 1.15 or above, and every read of 20 characters or more still fails at 1.0 (`SHORT_RTF_BAR` and `SHORT_READ_CHARS` in `apps/flutter/tool/device_flows.py`, reported in `speed_check.bars`). On a Galaxy Z Fold5 the 15-character read's median stayed about 1.07 after every cheap lever was measured: 2 predictor threads on a persistent pool, the carried decode and the worker placement. A read that short is mostly its fixed opener and first prefill. The bar is chosen by the ladder's own size, which the default ladder gives as 15, 30, 60, 100, 156 and 243.
- **The first read after loading no longer stalls on some Android phones** ([#986](https://github.com/dandelion-love/ggtts/issues/986)). On a Galaxy Z Fold5 the app's first read sometimes waited 13-35 s for its first audio, in 7 of 31 rounds pooled across recent builds, with the model already loaded. All of the wait was the first talker prefill, which took 12.9-25.3 s instead of 0.4 s. During it, Android's scheduler kept two of the talker's four threads on the one prime core. ggml's threads spin while they wait for each other, so every wait in the graph lasted a scheduler slice. On Android the talker's persistent threadpool now keeps its worker threads on the middle CPU cluster, the CPUs whose capacity is above the smallest and below the largest. The thread that runs the graph is left to the scheduler and gets the prime core to itself. Workers get the whole cluster rather than one core each, because a thread held to a single core that the CPU controller pauses has its affinity reset. Before each read the placement is checked against the CPUs the process may use then, because Android narrows them to the process's cpuset (on that phone 0-2 in the background, 0-6 in the foreground) and rewrites a thread's affinity when the process moves. When fewer middle CPUs are allowed than there are workers, they go back to every allowed CPU, so three workers are never held to one core. ggml's own thread placement compiles to nothing on Android, so ggtts sets it: it names the thread that starts the pool, and the workers inherit that name (`ggtts-cpu`). Nothing is pinned without a middle cluster large enough for the workers, or with `GGTTS_CPU_PIN=0`. A read logs where the workers went whenever that changes. Codes and audio are unchanged. In the app's size ladder, 11 rounds, the first read's first audio was 4.5-5.3 s every time, with the first prefill at most 0.78 s: 0 stalls in 11 rounds against 7 in 31 unpinned rounds pooled across recent builds (one-sided Fisher p about 0.10). With the screen off, a fresh CLI process on all CPUs read the 15-character line at RTF 1.05-1.09 pinned against 1.07-1.11 unpinned, 5 runs each; limited to CPUs 0-2, the workers went back to all three and both arms read at RTF 3.8-4.3. Every size's median RTF matched the unpinned build: 15 characters 1.07 against 1.10, 30 0.58, 60 0.63, 100 0.58, 156 0.49 and 243 0.55.

- **Android runs the code predictor on 2 threads on a persistent threadpool by default** ([#984](https://github.com/dandelion-love/ggtts/issues/984)). With `load.subtalker_threads` and `load.cpu_threadpool` unset, Android now uses 2 predictor threads (was 1) and `persistent` (was `per_compute`). Other platforms are unchanged, and setting either option still wins. Codes and audio are unchanged: on a Galaxy Z Fold5 every read's codes matched byte for byte. With the CLI, batched scheduler, 2 runs each, the 33-character read went from RTF 1.03 to 0.90-0.92, 95 characters from 0.72-0.73 to 0.62-0.64, 154 from 0.52-0.61 to 0.45, the 238-character story from 0.59 to 0.52-0.53, and two 120-character chunks from 1.15-1.28 to 1.01-1.08. The predictor went from 24.7-47.4 to 19.4-38.2 ms a frame across the 15- to 238-character reads, and from 52.8-58.2 to 43.5-46.0 on the 120-character chunks. First audio was earlier at every size. In the app's size ladder, 5 rounds each, the 15-character read went from RTF 1.16-1.28 to 1.04-1.11 (one round 1.53), 33 characters from 0.64-1.09 to 0.56-0.58, 95 from 0.64-0.71 to 0.57-0.58, 154 from 0.52-0.58 to 0.47-0.49 and 238 from 0.58-0.62 to 0.53-0.56.

- **The device flows run from a Windows host again, and the size ladder reads every size** ([#982](https://github.com/dandelion-love/ggtts/issues/982)). `apps/flutter/tool/device_flows.py` used to hand the flow texts to the app as one base64 dart-define. Flutter passes every define to Gradle on its command line, and with the size ladder that line was too long for Windows: the build failed before any flow ran. The texts now go to the test app's own external files folder as `flow_texts.json`, and only short values stay defines, held under 1,000 characters (`apps/flutter/tool/test_device_flows.py`). On a Galaxy Z Fold5, run from Windows, every ladder rung after the first had been reading the 15-character text. The flow typed into the text box while a discarded read still held it disabled, or after a read had left the device's text input stale. It now waits for the box to be enabled and sets the text if typing did not land. It fails the flow if the box does not then hold the rung's text. On that phone the ladder read 15 characters at RTF 1.18, 33 at 0.66, 59 at 0.76, 95 at 0.65, 156 at 0.53 and 243 at 0.57.

- **The release gate blocks slow clip sizes and any speed regression on the phone** ([#972](https://github.com/dandelion-love/ggtts/issues/972)). The app's device flows gain `size-ladder`: one read each of 15, about 30, 60, 100, 156 and 243 characters, cut at punctuation from the flows' own texts. `scripts/rc_gate.sh` fails the device stage when any of those reads is at RTF 1.0 or above. It also compares every read of every flow, the UI benchmark's median included, with the phone's stored baseline (`apps/flutter/tool/device_baselines.json`, keyed by phone model, flow and read label; seeded with v1.0.7 on a Galaxy Z Fold5). It fails when a read's RTF rises by more than 0.10 or 15% of the baseline, whichever is larger, or its first audio by more than 1.5 s. Stopped reads and replays are compared only with their own baselines, and a stopped read on first audio only: its RTF depends on when the stop lands, so it is reported and not judged ([#975](https://github.com/dandelion-love/ggtts/issues/975)). A baselined number a read does not give, such as an RTF line that does not parse, is listed as not compared. Each failure names the flow, the read, and the old and new numbers. The device report (`ggtts-device-flows/1`) now carries the ladder and a `speed_check` with the bars applied. Before, only the whole 243-character story was measured, and reads of 15 to 156 characters at RTF 1.0 to 1.45 passed. `device_flows.py --check-speed REPORT` prints the same verdict for any report, and `--record-baseline REPORT --release vX.Y.Z` stores a release's numbers.

- **Batched reads decode beside generation** ([#977](https://github.com/dandelion-love/ggtts/issues/977)). A new render option, `render.batch_decode` (`--batch-decode`; `auto`, `whole`, `carried`), says how the `batched` scheduler decodes its chunks. With `carried`, each row's frames go to the decode worker in 16-frame blocks while the batch is still generating, through the LiteRT decoder's carried-state signature. A chunk's decode is then mostly done when its row stops, instead of starting then. `auto`, the default, is `carried` where the decoder has that signature (Qwen3-TTS on LiteRT, so the Android profiles) and `whole` elsewhere. `whole` keeps the old decode, and `carried` on a decoder without the signature is refused before anything is drawn. Codes are unchanged. On the default Android decoder file the audio is unchanged too, byte for byte: its whole decode of a long chunk already runs the same carried blocks. On a Galaxy Z Fold5 with the CLI, 2 runs each, a 15-character line went from RTF 1.08 to 0.99-1.00, a 3-chunk short read from 0.98-1.05 to 0.94-0.95, the 154-character story start from 0.54-0.55 to 0.49-0.52, and two 120-character chunks from 0.90 to 0.84. A whole story was unchanged at 0.61-0.62. In the app the story start went from RTF 0.60-0.63 to 0.54-0.55. The 15-character line read 1.21-1.24 with `carried` against 1.21-1.55 with `whole`, so it is still above 1.0 in the app. `ggtts-book` refuses the option and decodes whole. A draw that sent no blocks (a chunk drawn alone, or a redraw) decodes whole. The render record and the timing and duration reports name the decode that ran (`batch_decode`: `whole` or `carried`, with `auto` resolved), and an engine other than Qwen3-TTS refuses `carried` before anything is drawn.

- **Short and medium reads on a phone start sooner and run faster** ([#971](https://github.com/dandelion-love/ggtts/issues/971)). Under the Android device profiles the Qwen3-TTS engine plans a read for its 4 batch rows: a short opening chunk (up to 12 characters, cut at a clause mark), then the rest split evenly at clause marks, never below 8 characters or across a clause. The `auto` scheduler now batches plans of 2 chunks or more (it took 3 before), and draws the opener alone only when the plan is longer than one batch. On a Galaxy Z Fold5 the 97-character benchmark passage went from RTF 1.42-1.53 to 0.68-0.76 with first audio 3.6-4.2 s (was about 15-16.5 s), and a 156-character read from RTF 1.05 to 0.62. The plan of a read that batched before (a long story that opens with a short title) is unchanged. A set `render.chunk_ceiling`, another scheduler, steering, a trace, layer stats or `frame_all` streaming keep the old plan. The audio of an affected read changes, because its chunks change.
- **The demo app no longer provides Android's text-to-speech engine** ([#941](https://github.com/dandelion-love/ggtts/issues/941)). The Flutter app is the only host, so the phone's text-to-speech settings list one "ggtts" engine, from the app you install. The demo's "Speak through Android's TTS" button is gone with it, and its screen now says other apps can send it text (share, or Read aloud in the selection menu) instead of offering it as an engine. The Flutter app's engine is unchanged.
- **Android's system engine names the Chinese voice as the default for Chinese** ([#944](https://github.com/dandelion-love/ggtts/issues/944)). An app that sets Chinese (`zh`, or `zh-HK`) on ggtts now holds the voice listed under Chinese, `zh-hk-ggtts-qwen3`, rather than the Cantonese-listed one; both are the same Cantonese voice, and Mandarin (`zh-CN`, `zh-TW`) still has none. android/README.md now says how to make ReadEra's multilingual mode read Chinese text with ggtts: it files Chinese-script text under Chinese, and with no voice chosen there it reads with Google's engine without asking ggtts, so ggtts must be chosen under Chinese.

### Measured speed

Galaxy Z Fold5, default 1.7B model (4-bit talker), the app's default settings. RTF is generation time over the audio produced, with the model already loaded; below 1 is faster than real time. First audio is the time from Speak to the first piece handed to playback.

| Read (characters) | RTF, median [range] | First audio, median | v1.0.7 | Rounds | Silence after the first piece |
|---|---|---|---|---|---|
| 15 | 1.07 [0.98–1.11] | 4.8 s | RTF 1.33, 5.9 s | 9 | none |
| 19 | 1.02 [0.96–1.34] | 3.5 s | not measured | 9 | none |
| 24 | 0.79 [0.74–0.85] | 3.7 s | not measured | 9 | none |
| 33 | 0.58 [0.54–0.60] | 3.9 s | not measured | 9 | 0.1 s |
| 59 | 0.64 [0.64–0.66] | 2.8 s | not measured | 3 | about 4.0 s |
| 95 | 0.60 [0.58–0.62] | 2.5 s | not measured (97-character passage: RTF 1.44, 15.2 s) | 3 | about 8.3 s |
| 154 | 0.51 [0.50–0.52] | 2.5 s | RTF 1.02, 17.3 s | 3 | about 16.8 s |
| 238 (whole story) | 0.54 [0.54–0.55] | 1.9 s | RTF 0.64, 2.6 s | 3 | about 20.6 s |

Command line on the same phone and build (`ggtts-render --story`, `hk_voice_343`, a fresh process per read), RTF median: 15 characters 1.24, 19 1.08, 24 0.86, 33 0.67, 59 0.57, 95 0.59, 154 0.44, 238 0.50.

Every device flow against v1.0.7, same phone, one run each (release-gate device report at rc `72b5da87`):

| Flow / read | v1.0.7 RTF, first audio | v1.0.8 RTF, first audio |
|---|---|---|
| short line (15 characters) | 1.33, 5.9 s | 1.04, 4.8 s |
| UI benchmark passage (97 characters), median | 1.44, 15.2 s | 0.59, 3.1 s |
| story start (154 characters) | 1.02, 17.3 s | 0.59, 4.0 s |
| whole story (238 characters) | 0.64, 2.6 s | 0.55, 2.3 s |
| long chunks (chunk ceiling 120, two chunks of about 33 s) | 1.26, 80.6 s | 0.89, 59.2 s |
| replay: story start rendered / rendered again | 0.84 / 0.83, 13.9 / 13.2 s | 0.51 / 0.47, 2.8 / 2.4 s |
| replay: spoken again from saved audio | first audio 0.5 s | first audio 0.3 s |
| voice `hk_voice_777` on the ggml decoder | 3.72, 15.2 s | 2.95, 15.0 s |
| EPUB chapter start (stopped) | 0.90, 5.9 s | 0.90, 6.1 s |
| stop and speak again: the stopped read | 1.37, 2.6 s | 1.19, 2.2 s |
| stop and speak again: speak again | 0.67, 2.4 s (not comparable) | 1.04, 4.4 s |

The v1.0.7 "speak again" figure is not comparable: that release's flow typed into the text box before it was enabled, so it re-read the whole 243-character story (73.1 s of audio). [#982](https://github.com/dandelion-love/ggtts/issues/982) fixed the flow, so the read is now the 15-character line, and its RTF matches the short-line read.

**Known issue: a pause after the first piece on medium and long reads.** From about 59 characters up, a read opens with a short first piece of about 2 s of audio. The next piece is the first row of a 4-row batch and plays only once that row is generated, so playback stops for 4 s (59 characters) to about 20 s (whole story). The read still finishes well under real time. Live reads will plan pieces against the measured generation rate in [#672](https://github.com/dandelion-love/ggtts/issues/672); the per-piece evidence is on [#918](https://github.com/dandelion-love/ggtts/issues/918). With a chunk ceiling of 120, first audio waits for the whole first chunk (59 s above).

**Release gate.** CPU (fmt, clippy, build, test) and the Qwen GPU stage passed. Kitten's GPU stage is incomplete, as in earlier releases. The device report ran every flow except `fresh-install`, which was not run for this release, so the device stage is recorded as waived. Without the waiver the stage fails only on "speak again", against the non-comparable v1.0.7 figure above. Every size-ladder read is under its bar.

**Method.** App: a debug build of the `uiflows` test package from rc `665674a6`, `apps/flutter/tool/device_flows.py`'s `size-ladder` flow, decoder `litert-gpu-fp16`, scheduler `batched`. Each round started at a battery of 33.0 °C or lower with saved reads cleared. Rounds at 15–33 characters include 2 order-control rounds, in which the 24-character read ran first and was no faster. On the command line every chunk was generated on its first draw: frames generated equal the frames written, and frames × 80 ms equals the decoded audio. Two rounds interrupted by another app's sign-in screen are excluded. Gaps are measured from the engine's per-piece hand-over times.

## v1.0.7 (2026-12-08)

### Added

- **Export EPUB books offline on Windows.** Render an audiobook at full speed into FLAC or M4B, with cancellation and resumable output. EPUB support is shared with the app; the standalone book executable has been retired.
- **The Flutter app is Android's system text-to-speech engine "ggtts"** ([#940](https://github.com/dandelion-love/ggtts/issues/940)). Other apps (reading apps, Settings' "Listen to an example") read Cantonese with the voice the app last loaded, without the app open. The service opens that voice's model files from the app's shared model folder through the folder's grant; with no voice loaded yet it reports the voice as not installed, as it does when the grant is revoked or a file has moved. The app's own reads and the system engine take turns: a system read is refused while the app reads, and the app shows "Android's text-to-speech is reading with ggtts" while a system read runs. Loading a model in the app takes the same turn, so the app does not load a second model while a system read runs, and the voice is handed to the system engine only once the app's load succeeds. When an app read starts, the system engine's model is released, so it is not resident twice; a system read that starts while the app holds an idle model still loads its own beside it ([#953](https://github.com/dandelion-love/ggtts/issues/953)); the system engine also gives it back when Android asks for memory. Both the app and the demo now answer Settings' voice-data check with the languages that have a saved voice, so Settings lists "Cantonese (Hong Kong)" under Language and its Play button speaks; before, the list was empty and Play stayed silent.

### Changed

- **Shared adaptive planning and buffering are available as an opt-in for compatible app playback.** The shared planner starts with a shorter opening and adapts later chunks to available playback reserve. Set a positive `output.adaptive_buffer_ms` to use it. On Android, EPUB follow-along (highlighting the spoken text) works only with this opt-in: by default it is off, as in v1.0.6. With the opt-in, it uses playback progress and speech boundaries to highlight verified text. The default stays v1.0.6's chunk planning: on a Galaxy Z Fold5 it reached a story's first audio in 2.5 s at RTF 0.60, against 10.2 s at RTF 0.73 with shared adaptive planning (median of 3 alternating reads each).

- **The Android system engine is now its own library, `android/system`, ready for a second app to host** ([#764](https://github.com/dandelion-love/ggtts/issues/764)). It holds the language rules, the saved voice, the shared loaded engine, synthesis into the platform callback, and the settings sample sentence with its activity. The demo builds on it and behaves as before. The Flutter app will host the same engine next ([#939](https://github.com/dandelion-love/ggtts/issues/939), [#940](https://github.com/dandelion-love/ggtts/issues/940)), so there is one engine and no second copy.
- **Batched reads deliver finished rows while the batch keeps generating** ([#918](https://github.com/dandelion-love/ggtts/issues/918)). With row refill, a finished row was decoded early but held until every row finished. It is now queued for the sink in plan order as soon as it is decoded. Ordering, redraw, refusal and the batch timing report are unchanged. On one Galaxy Z Fold5 story (single runs): first audio 3.0 s, full RTF 0.56, the second piece's callback gap 23.3 s instead of 39.7 s, one underrun. The remaining pause is still large, and the callback wait is not a direct measure of audible silence.
- **The Android system engine also lists its Cantonese voice under Chinese (Hong Kong)** ([#944](https://github.com/dandelion-love/ggtts/issues/944)). A reading app that picks voices by locale, such as ReadEra in its default multilingual mode, offers only voices with a Chinese locale for Chinese text, and so never offered ggtts. The voice is now listed as `yue-HK` and as `zh-HK`, both the same model. No voice is listed for `zh-CN` or `zh-TW`.
- **The Flutter app's Android build carries the Kotlin binding and the shared system engine** ([#939](https://github.com/dandelion-love/ggtts/issues/939)). Its native library is built with the JNI entry points, so one `libggtts_ffi.so` serves Dart and Kotlin, and `check_android_apk.py` refuses an APK without them. The app compiles `android/ggtts` and `android/system` from their own sources. This prepares the app to host the Android system text-to-speech engine (#940); it registers no engine yet.

### Fixed

- **Reading apps reach ggtts for a Chinese book** ([#932](https://github.com/dandelion-love/ggtts/issues/932)). The Android system engine now reads Chinese asked with no region (`zho`, as a reading app asks for a Chinese book) with the Cantonese voice. Before, it answered "not supported", and the app fell back to another installed engine, which read the text in Mandarin even with ggtts as the default engine. Chinese for a named region other than Hong Kong (`zho-CN`, `zho-TW`) asks for Mandarin and is still refused.
- **"Listen to an example" plays with ggtts selected** ([#933](https://github.com/dandelion-love/ggtts/issues/933)). The phone's text-to-speech settings ask the engine for a sample sentence, and the platform has no Cantonese one of its own, so Play made no sound. The demo now answers that request with a sentence in Cantonese or English.

## v1.0.6 (2026-12-06)

**On Android the default decoder now carries context between GPU blocks: on a Galaxy Z Fold5 a 76 s story rendered in 51 s instead of 70 s.** All four runs generated identical codec codes.

### Changed

- **The default Android LiteRT decoder carries context between fixed-size GPU blocks** ([#820](https://github.com/dandelion-love/ggtts/issues/820)). Long chunks no longer need a larger decoder window or a CPU fallback, and the default decoder file has no unused whole-window graphs. The new file is downloaded and verified like the previous default. On one Galaxy Z Fold5, two batched runs of the same 76.44-second story rendered in 50.92–51.14 seconds versus 69.58–70.72 seconds with the earlier decoder; all four generated identical codec codes. Decoder outputs are not bit-identical. A listener found one stateful FP16 clip acceptable and heard the same pronunciation errors on both decoders; this is not a broad quality verdict. Explicit decoder files still work, and a file without carried state retains the existing long-chunk fallback.

## v1.0.5 (2026-12-05)

**The default 1.7B model now reads a story faster than real time on a Galaxy Z Fold5: RTF 0.98, down from 1.16.** Batched reads keep every row busy. Adaptive buffering works with the batched default again.

### Changed

- **Batched reads keep every row busy, so a phone reads faster** ([#811](https://github.com/dandelion-love/ggtts/issues/811)). Under the `batched` scheduler (the Android default since v1.0.3), a chunk that finishes now hands its row to the next chunk at once. Before, each batch of four chunks ran as long as its longest one, and a short last batch ran with empty rows. The audio is unchanged. On a Galaxy Z Fold5, a 1.7B story read went from RTF 1.16 to 0.98, with generation 37% shorter. A read's timing report now lists one batch, `batches: [[1, 2, …]]`. Set `GGTTS_BATCH_REFILL=0` to draw batches of four as before.

### Fixed

- **A story read with adaptive buffering on no longer fails after it finishes rendering** ([#907](https://github.com/dandelion-love/ggtts/issues/907)). Since v1.0.3, when `auto` batches a read, the render can finish well ahead of playback and leave more than 35 s of audio queued. The app waited a fixed 35 s for that audio to play, then reported "Read failed" while the read was still playing. It now waits for the audio still queued plus 35 s, so a consumer that stops making progress still times out.

## v1.0.4 (2026-12-05)

**A read that `auto` batches is now recorded as batched, from its start.** This fixes v1.0.3's known issue.

### Fixed

- **A read that `auto` batches says so from its start** ([#899](https://github.com/dandelion-love/ggtts/issues/899)). In v1.0.3 its settings record and its `read start` log line named `overlapped`, identity `exact`, while the timing report named `batched`. They now name `batched`, identity `distribution`, `picked_by` `auto`, in every front end, from the same decision that picks the scheduler.

## v1.0.3 (2026-12-05)

**On a phone the 0.6B model now reads a story faster than real time, by default.** On Android, `render.scheduler` `auto` now batches a story's chunks, rendering several at once, instead of overlapping them one after another. Measured on a Galaxy Z Fold5, story text, `android-gpu` profile, median RTF (render time over audio length; below 1 is faster than real time):

| Model | Overlapped (v1.0.2's default) | Batched (v1.0.3's default) |
|---|---|---|
| 0.6B, 8-bit talker | 1.01 | **0.57** |
| 1.7B, 4-bit talker (the default model) | 1.49 | 1.13 |

First audio for the 0.6B story came after 6.5 s instead of 10.8 s, and a streamed 1.7B story after 16.1 s instead of 28.0 s. **The default 1.7B model is still slower than real time on this phone**, so its playback still has gaps.

Batched output is not bit-identical to overlapped output. It is the same model sampling the same distribution: in 10 of 11 renders on the Fold5 the audio was byte-identical, and in the other it differed. A read's timing report names the scheduler as `batched`, picked by `auto`. Desktop profiles keep the overlapped scheduler. **Known issue:** when `auto` batches a read, its settings record and its read-start log line still name `overlapped`, with identity `exact` ([#899](https://github.com/dandelion-love/ggtts/issues/899)).

### Added

- **The Android app plays a finished read again from its saved audio, with no model load and no render** ([#862](https://github.com/dandelion-love/ggtts/issues/862)). Speak replays the newest completed, unsaved read with the same text, model files (by SHA-256 on the shared model folder, by path, size and time otherwise), voice and render settings, seed included. Any change renders anew, and **Render again** forces a render. A stopped or failed read is never replayed. The app keeps the 20 newest completed, unsaved reads, and saved reads are never removed. If the saved audio cannot be played, the read renders.
- **`observe.log_level` reaches every front end, and the engine's log goes to each one's own log** ([#865](https://github.com/dandelion-love/ggtts/issues/865)). A load document's `observe.log_level` (C ABI, Kotlin, Python) sets which engine events are logged; it was refused before. On Android they go to logcat, as in v1.0.2. In Python they go to the `logging` logger `ggtts`, through `pyo3-log`. `ggtts-render` logs a read's `start`, `piece` and `end` events on stderr at `--log-level`, the same events the bindings log: the scheduler, the chunk plan and each streamed piece's timing. The level belongs to the process: the last load that names one sets it. `observe.log_format` stays refused by the bindings, since the platform's log owns the format. At the default level, logging made no measurable difference to a CPU render on desktop (within run-to-run spread, under 0.2 ms in the subscriber). See `docs/timing-and-logging.md`.
- **The app's Settings offer the scheduler** ([#828](https://github.com/dandelion-love/ggtts/issues/828)). **Fastest available** (the default) leaves `render.scheduler` to the engine's `auto`; each scheduler the engine lists can be chosen instead, and is saved with the other render settings. A scheduler the engine refuses for the loaded model shows the engine's error naming the option and offers the default.

### Changed

- **The engine's notices are log events, not stderr lines.** The CPU variant ggml loaded, a thread count lowered to the CPUs allowed, and the ARM weight repack are `tracing` events at target `ggtts` (info, warn and info). `ggtts-render` still prints them on stderr at the default level, now in its log format, and a host sees them in its own log. A check in CI refuses a new `eprintln!` in the engine crates (`scripts/check_eprintln.py`).
- **On Android, `render.scheduler` `auto` batches a story** ([#885](https://github.com/dandelion-love/ggtts/issues/885)). Under the `android-gpu` and `android-cpu` profiles, `auto` picks `batched` when a read has three or more chunks, the model batches, and nothing refuses it; otherwise it picks as before. Set `render.scheduler` `overlapped` to keep v1.0.2's behaviour.

### Fixed

- **Saved reads play on Android** ([#862](https://github.com/dandelion-love/ggtts/issues/862)). The app wrote FLAC with variable block sizes and no frame-size bounds. Android's MediaPlayer refuses both (tested on a Galaxy Z Fold5, Android 17), so a saved read did not play in the app, and may not have played in an Android app it was shared to. New reads use fixed 4096-sample blocks and record their frame sizes. **Reads saved before this fix keep the old layout and still do not play on Android.** They are valid FLAC, and ffmpeg and desktop players decode them. Converting them is [#895](https://github.com/dandelion-love/ggtts/issues/895).
- **Saving the app's settings no longer resets the voice chosen on the read page** ([#877](https://github.com/dandelion-love/ggtts/issues/877)). The voice a person picked is kept when the model reloads, unless the saved voice itself changed or the new model has no such voice.

## v1.0.2 (2026-12-05)

A fix release for the Android app, tested on a Galaxy Z Fold5. A story chunk longer than the GPU decoder's file no longer gets the app killed for memory. An app update now sets the app up again for its new library. Each Android load is about 1 s faster after the first. Frame streaming works on the GPU decoder.

**First audio is still not real time on a phone.** On the Fold5 the app generates a story at RTF 1.3 (slower than it plays), and the command line at 1.65. With the default settings, a 73 s story's first audio came 17 to 18 s after Speak, with gaps of 16 to 17 s in all. "First chunk by frame" brings first audio to 3.3 to 3.7 s, but the wait comes back as a gap of about 25 s after the first line. That is why it is not the default. Playback without gaps needs generation faster than real time on the phone.

### Added

- **`ggtts_version()` (C ABI 14) names the library's build, `"<version> <commit>"`.** A `ggtts_configure` report records the same value as `ggtts_build`, and its `ggtts` field is now the release tag rather than the crate's placeholder version ([#843](https://github.com/dandelion-love/ggtts/issues/843)).
- **On Android, each read logs its settings, chunk plan and piece timings to logcat (`adb logcat -s ggtts`).** A render through the bindings emits `tracing` events: at the start, the resolved scheduler, stream unit, backend and characters per chunk; then each piece's audio length and hand-over time; then the totals: the outcome (`done`, `stopped`, `cancelled` or `failed`), audio seconds, the RTF in engine time (time inside the caller's callback, such as playback backpressure, left out, as the app's panel does), the wall time and the first piece's time. A whole read logs its totals from the samples it returns. Nothing is built when no subscriber takes `ggtts` at `info`. The C ABI and Kotlin route them to logcat through `tracing-android`'s layer at `info`, unless the host installed its own subscriber. Elsewhere nothing is written unless the host installs a subscriber ([#865](https://github.com/dandelion-love/ggtts/issues/865)).
- **`render.first_chunk_ceiling` (`--first-chunk-ceiling`): a story's first chunk can close early, at the last clause mark within this many characters** ([#863](https://github.com/dandelion-love/ggtts/issues/863)), so a long opening sentence starts playing sooner. Off by default; a first clause longer than the value, a one-chunk paragraph, and a text it does not split are planned exactly as before. `ggtts-book` and `ggtts-render --text` refuse it.

### Fixed

- **On Android, a chunk longer than the GPU codec decoder's file no longer runs the app out of memory.** Since v1.0.1 such a chunk decodes on ggml, but in one graph whose memory grows with the chunk, about 5.8 MB a frame: on a Galaxy Z Fold5 the system killed the app on 20 s chunks. It now decodes through ggml's carried stream, 12 frames at a time with every earlier frame's context kept. On a desktop CPU, a 416-frame chunk peaked at 0.50 GB of resident memory instead of 2.73 GB, and decoded a little faster. Its samples are not bit-identical to the one-graph decode: on two real 410- and 416-frame chunks they differed by at most 670 in 32,767, 4 to 5 on average ([#869](https://github.com/dandelion-love/ggtts/issues/869)). On the phone it is slow: on the Fold5, a story chunked into 20 s chunks gave first audio after 121 s, because each such chunk takes about 70 s to decode on the CPU ([#820](https://github.com/dandelion-love/ggtts/issues/820) would decode them on the GPU).
- **`render.stream_unit` `frame` and `frame_all` work with the LiteRT codec decoder** ([#863](https://github.com/dandelion-love/ggtts/issues/863)). On Android with the `android-gpu` profile, choosing "First chunk by frame" or "All chunks by frame" failed every read at once ("the LiteRT decoder cannot stream with carried state"). A codec decoder that carries no state between blocks now streams by the exact prefix decoder, which re-decodes the chunk so far each second. On a Galaxy Z Fold5, first audio for a 73 s story came 3.3 to 3.7 s after Speak with `frame`, against 17 to 18 s with `chunk`.
- **After an app update that changes the library, the Flutter app no longer uses the device profile the old library picked.** A kept configure report is used only when its `ggtts_build` is the loaded library's; another build's, one naming none, or one that cannot be read is treated as stale, and the next configure runs again ([#843](https://github.com/dandelion-love/ggtts/issues/843)).
- **An Android load no longer re-hashes the codec's LiteRT file every time** ([#827](https://github.com/dandelion-love/ggtts/issues/827)). The check that the default export is the pinned file is now remembered against the file's identity: its size and modified time, plus its device and inode on Unix. It is remembered in the process, and across runs in a small record under `<model cache>/pinned-checks/`. A changed file is hashed again, and a missing or unreadable record is rewritten. This removes about 1 s from every app load after the first, including the reload when the voice changes.
- **The app's adaptive status line labels its speed as the slowest recent window**: "RTF x.xx (slowest recent)", or "no audio in the recent windows" ([#859](https://github.com/dandelion-love/ggtts/issues/859)). The buffer plans against the slowest of the last three generation windows, so the line now says which figure it shows. Before, it could read as the whole read's RTF.
- **The app's first-audio time is stamped at the first PCM push the output accepted** ([#689](https://github.com/dandelion-love/ggtts/issues/689)). The read worker stamps the monotonic clock at that push, and the reader measures from it instead of from when the message reached the UI, which added the message's delivery time. The read log gains `ggtts-read event=first_audio stream_ms=…`, once per read, counted from the stream start, so model loading (`event=load`) stays separate. It is still software handoff, not audible playback.

## v1.0.1 (2026-12-05)

The first major release. It carries everything in v0.1.0 and the changes below. v1.0.0 was tagged but never released: its Android app failed long reads on the GPU codec decoder (see Fixed), and v1.0.1 is that release with the fix. A fresh install now sets itself up for its device: the device profile picks the fastest speed-only settings for it, and the install fetches only the files that profile renders with.

**Device profiles and measured speed, default 1.7B model (4-bit talker).** RTF is generation time over audio length, model load excluded; lower is faster, and below 1 is faster than real time. The app figures also include the wait for the first piece.

| Profile | Where `auto` picks it | What it sets | Measured |
|---|---|---|---|
| `desktop-cpu` | a desktop with no CUDA device named | threads: performance cores, at most 8; overlapped scheduler | i9-12900K, Windows app: story RTF 0.61, short lines 0.88 (0.71 and 1.31 at the old 4 threads) |
| `desktop-cuda` | `load.device` `cuda` in a CUDA build | overlapped scheduler on the GPU | RTX 3080 Ti, Windows app: story RTF 0.47, short lines 0.13 |
| `android-gpu` | an Android build with LiteRT | 4 threads, codec decode on LiteRT's GPU at fp16 (then fp32 GPU, then ggml; ggml where no OpenCL driver loads), 1 code-predictor thread | Galaxy Tab S9, Flutter app, first story read after a fresh install, nothing named: RTF 1.16–1.36 (n=2), so the app reads slower than real time on this phone. 1.16 with default settings; 1.36 with adaptive buffering at 10 s (first piece after 31.7 s, RTF 0.91 after it). The command line alone renders a story at RTF 0.98, which is not the app's speed |
| `android-cpu` | other Android builds | 4 threads, ggml decode, 1 code-predictor thread | Galaxy Tab S9, command line: story RTF 1.61 (one run) |

Desktop numbers are the median of 3 rounds, one app launch per arm per round, idle-gated, from the Flutter desktop app's diagnostics build. Android numbers are from the Galaxy Tab S9 (Snapdragon 8 Gen 2), each started cool (thermal gate): the command-line `android-gpu` story is the median of 3 renders and the `android-cpu` story is one render; the two app reads are first reads of a 45 to 46 s story on release builds of rc carrying the GPU memory fix (#852), one with adaptive buffering on, and their RTF includes the wait for the first piece.

**First audio is not yet real time on a phone.** On a Galaxy Z Fold5, the app built from this release read a 154-character text (voice `hk_voice_777`, default settings, so the decoder resolved to `litert-gpu-fp16`) to the end: 9 of 9 pieces, 84.1 s of audio, RTF 1.47 (1.44 in the engine alone). The first audio came 29.2 s after Speak, of which 9.1 s was reloading the voice and 18.0 s generating the first piece. Playback ran dry 3 times, 31.7 s in all. Starting within a few seconds and playing without gaps is tracked in [#863](https://github.com/dandelion-love/ggtts/issues/863).

### Added

- **Device profiles: `load.profile` (`--profile auto|android-gpu|android-cpu|desktop-cuda|desktop-cpu`).** One value picks the speed-only settings that are fastest on a kind of device, and every front end resolves it in the same step. Unset is `auto`, which picks from the platform: `android-gpu` on an Android build with LiteRT, `android-cpu` on other Android builds, `desktop-cuda` when `load.device` is `cuda` in a CUDA build, and `desktop-cpu` otherwise. An option given explicitly always wins over the profile. `ggtts-render`'s timing report records the profile and the platform facts it was picked from.
- **The app's audio timing panel opens with the read's real-time factor.** Its first line gives the RTF (generation time over audio length, below 1 is faster than real time; model load is not counted), the generation time and the audio length, then the RTF after the first piece arrived, so the time to first audio is set apart. A read that was stopped or failed says "so far", and a read longer than the panel's 128 pieces says the line covers only those.
- **The app installs by device profile.** A first install fetches exactly the files of the profile configure picks (the codec's LiteRT export only where the profile decodes with it), an install lacking an optional file its profile names still loads and offers it in one line, and **Optimize for this device** picks again and fetches what the new profile names.
- **A person can set their install up for their device once: configure.** It picks the device profile (`auto`, or the one named), downloads the files that profile renders with that the cache lacks (never offline), and saves the choice in the cache root, so every later load with no `load.profile` uses it (`picked_by: configured` in the timing report). `--profile auto` picks from the platform again, and an option given explicitly still wins. It is one function every front end calls: `ggtts-render --configure`, the C ABI's `ggtts_configure` (ABI version 13), Python's `ggtts.configure()` and Kotlin's `Ggtts.configure()`.
- **Qwen3-TTS can decode a chunk while the next one generates: `render.scheduler` `overlapped` (`--scheduler overlapped`), with the same audio.** Chunk k's codec decode runs on its own thread while chunk k+1's first draw generates; everything else (the judge, redraws, the trace, the stream's order) stays as `sequential` runs it, and the tokens and samples are byte-identical. A sink that refuses a piece stops the render before chunk k+2 generates. `load.decoder_threads` (`--decoder-threads N`) sets the decoder's CPU threads; given or not, generation's and the decoder's threads together are capped at the CPUs the process may use. The codec decoder now lives on one long-lived thread from load, so a GPU runtime's delegate is always used from the thread that created it. With nothing named, the default scheduler runs it where it can (see Changed).
- **Qwen3-TTS can draw a story's chunks in batches: `render.scheduler` `batched` (`--scheduler batched`).** The first chunk is drawn alone, so it is heard as soon as `sequential` would give it; the following chunks are then drawn in batches of 4 through one pass while the earlier ones decode on the decoder's thread, and are judged and kept in order. Each chunk keeps its own seed, but a batched row is summed in another order, so the audio has the same distribution as `sequential`'s, not the same samples, and the default scheduler never picks it. A rejected chunk is redrawn alone. Named, it refuses a trace, hooks, steering, layer statistics and every chunk streamed by frame.
- **`cp_requant.py` now makes a 4-bit Qwen3-TTS talker by default: `crates/ggtts-qwen3-tts/scripts/cp_requant.py IN OUT` is `--type q4_0 --scope blocks`.** `--scope blocks` requantizes only the transformer blocks' linear weights (talker and code predictor); heads, embedding tables, projections and norms stay as they are. From the released 1.7B q8_0 talker it gives a 1233 MiB file against 1943, about 1.45x faster generation on a desktop CPU, and a blind listen of short lines found it not worse than q8_0; from the 0.6B it gives 676 MiB against 924. `--type q8_0` keeps the 8-bit weights, and `--scope code-predictor` is what the script did before. Without `--libggml` the script quantizes with gguf-py (q4_0 and q8_0; the K types still need `--libggml`). The default 1.7B download is now that file (see Changed).
- **On Android the Qwen3-TTS codec decoder can run on the phone's GPU: `load.codec_runtime` `litert-gpu` (`--codec-runtime litert-gpu --codec-litert FILE`).** LiteRT decodes at fp32 on the GPU, with the CPU for the few ops the GPU cannot run. On a Galaxy Z Fold5 a 10 s line rendered in 1.77 s per second of audio, against 2.44 on ggml and 2.15 on `litert-cpu`, with `litert-cpu`'s audio (correlation 0.99981 against ggml). `FILE` must be exported by the current `codec_export_shared.py`, which marks it as carrying the GPU fixes; an older file is refused. Each window of the file takes about 1 GB of GPU memory, so for the GPU export one window (`--frames 192`, 1.35 GB, 1.81 s per second). The Android AAR, demo APK and Flutter APK now also ship LiteRT's GPU accelerator `libLiteRtClGlAccelerator.so` 2.4.1, pinned by sha256. It is refused at load when no GPU accelerator registers, never run on the CPU alone, and every LiteRT load failure is a refusal of `load.codec_runtime` (with that key) so an app can offer ggml instead. `litert-gpu` always decodes at fp32; fp16 is its own value, below. The Flutter APK is the app; the Kotlin demo APK is a developer sample.
- **The GPU codec decode at fp16 precision, opt-in: `load.codec_runtime` `litert-gpu-fp16` (`--codec-runtime litert-gpu-fp16 --codec-litert FILE`).** The same LiteRT GPU decode as `litert-gpu`, with the same file, library and refusals, at fp16 instead of fp32. On a Galaxy Z Fold5 it took about 119 ms per second of audio against 262 at fp32, with about half the GPU memory. Its output is measurably different from fp32's on the spectrum, with no rise in ASR errors, and a blind A/B listen heard no difference on 6 of 6 pairs (6 pairs, one voice, one phone GPU, Adreno 740); other GPUs are unmeasured. It is never the default, and `litert-gpu` is unchanged. Apps that list the engine's `capabilities.codec_runtimes`, such as the Flutter app's decoder picker, offer it where LiteRT is built.
- **A persistent CPU thread pool for Qwen3-TTS, opt-in: `load.cpu_threadpool` `persistent` (`--cpu-threadpool persistent`).** The talker and the decoder each keep one ggml thread pool for the load, sized to the thread count, instead of starting threads for every compute; each compute is capped at the pool's size. The audio is byte-identical. On a Galaxy Tab S9 it gave no end-to-end gain (story RTF 1.091 both ways), so `per_compute` stays the default.
- **The Flutter app shows its adaptive buffer and generation speed while it reads.** With adaptive buffering on, a status line gives the pending render buffer against its target (red when empty, amber below target, green at or above it) and the recent generation speed, with measuring, stale, paused and last-observed states. It describes the software buffer only: audio already handed to the output is not included, and it does not establish that playback is continuous.

### Changed

- **On an Android device where no OpenCL driver loads, an unnamed `load.codec_runtime` decodes with ggml rather than on LiteRT's GPU.** Without OpenCL, LiteRT's GPU runs on its OpenGL delegate. That delegate is not checked against ggml's output, and on a Galaxy Tab S9 its GPU memory grew from 1.19 GB to 5.39 GB over one long read until Android ended the app; on OpenCL the same read held 2.74 GB. The engine probes the OpenCL libraries LiteRT looks for (`libOpenCL.so`, `libOpenCL-pixel.so`, `libOpenCL-car.so`) once per process. Without one, an unset or `auto` runtime skips LiteRT, the load does not fetch the export, and a load notice says why. A named `litert-gpu-fp16` or `litert-gpu` is still used as named, with a warning. Desktop builds and devices with OpenCL are unchanged. An Android app reaches the vendor OpenCL library only if its manifest declares it with `<uses-native-library>`, as the Flutter app's now does ([#853](https://github.com/dandelion-love/ggtts/issues/853)). No device without OpenCL was tested; that path is covered by tests only.
- **On a desktop CPU an unset `load.threads` is now the machine's performance cores, at most 8, instead of 4.** It is the `desktop-cpu` profile's setting (see Added). On an i9-12900K a single line went from RTF 1.31 to 0.88, and the audio is byte-identical at every thread count. Android and CUDA keep 4. Pass `--threads 4` for the old count.
- **The Flutter app's Android playback no longer holds generation while a piece plays.** Handing a piece to Android's AudioTrack used to take about as long as the piece itself, because the track holds only a fraction of a second, so the next chunk was not generated until the last one had nearly finished. The app now queues up to 20 s of audio (960,000 samples at most) in front of the track and returns at once, in order; a full queue makes the handoff wait, pause holds the queue and stop discards it. Generation slower than playback still leaves gaps.
- **On Android builds with LiteRT, the default Qwen3-TTS model decodes on the phone's GPU with nothing named.** When the codec is the default model's (resolved from the cache, or given as a file whose size and sha256 are the release codec's, as the app's are) and no `load.codec_litert` is given, the load takes the codec's LiteRT export, `qwen-codec-12hz-litert-w64-192-fp16-gpufix1.tflite` (232,413,728 bytes, sha256 `ad357370…12b2d4`). It is downloaded into the model cache and verified like the model files. It holds decode sizes of 64, 96, 128, 160 and 192 frames, and each chunk is right-padded to the smallest that holds it; the decoder is causal, so the padding cannot change the kept samples, and nothing is truncated. A chunk longer than 192 frames decodes on ggml (see Fixed). On a Galaxy Tab S9 it gives the same samples as the 192-frame file in about half the decode time. A given codec, a given LiteRT file, `load.codec_runtime` `ggml` or `litert-cpu`, a CUDA talker, and every other platform are unchanged. If the file cannot be had (offline and not cached, or a failed download), the load says so and decodes with ggml.
- **An unnamed `load.codec_runtime` no longer tries LiteRT on the CPU.** It tries `litert-gpu-fp16`, then `litert-gpu`, then `ggml`, so a device whose GPU does not load falls to ggml. On a Galaxy Tab S9, LiteRT on the CPU took 11.6 s to decode 19 frames of the fp16 file and then crashed at exit (#823). Named, `litert-cpu` runs as before.
- **With nothing named, a render uses the fastest settings: the GPU fp16 codec decode and the overlapped scheduler.** `load.codec_runtime` unset with a LiteRT decoder file (`--codec-litert FILE`) now decodes on `litert-gpu-fp16`, falling back to `litert-gpu`, then `litert-cpu`, then `ggml`, when one fails to load; without a file it is `ggml`, as before. A runtime named explicitly is used or refused, as before. `render.scheduler` now defaults to `auto`: `overlapped` on Qwen3-TTS, `sequential` where `overlapped` would refuse, with the same audio either way. The capabilities statement carries `backend`, which names the codec runtime that loaded, and records name the scheduler that ran. In the Flutter app, the Decoder runtime setting's default is **Fastest available**. A file beside `load.codec_runtime` `ggml` is still refused.
- **On arm64 phones the 4-bit Qwen3-TTS talker now runs on ggml's repacked ARM kernels, as the 8-bit one does.** Q4_0 weights in the talker and code predictor go to the CPU repack buffer where ggml has a Q4_0 layout for the CPU (NEON with dot product or i8mm, rows a multiple of 4); before, only Q8_0 weights did. On a Galaxy Z Fold5 at 4 threads the default 1.7B generates a frame in 76 ms against 118 unrepacked and 96 for the q8_0 talker; on a Galaxy Tab S9 with the overlapped scheduler and the GPU decoder a story renders in 1.14 s per second of audio against 1.43 for q8_0. As with the 8-bit repack, the audio differs slightly from an unrepacked render, because the kernels sum in another order. `GGTTS_CPU_REPACK=0` turns it off. Desktop builds are unchanged.
- **The default 1.7B model downloads a 4-bit talker: `hk-cantonese-1.7b` is now `qwen-talker-hk-cantonese-cc0-v0.0.5-q4_0.gguf` (1,298,869,472 bytes, sha256 `90ab4088…b762f`) with the same codec, 1.59 GB in all instead of 2.33.** It is the v0.0.5 q8_0 talker with its transformer blocks' linear weights requantized to Q4_0 (`cp_requant.py`'s default); heads, embeddings and norms are as released. It generates about 1.45x faster on a desktop CPU and was judged not worse than q8_0 in a blind listen. The 8-bit talker stays available as the named model `hk-cantonese-1.7b-q8` (`--model hk-cantonese-1.7b-q8`). A cache holding only the q8_0 talker downloads the new file on the next default render; the codec is reused.
- **On Android the Qwen3-TTS code predictor now runs on 1 CPU thread by default (`load.subtalker_threads` unset is 1 there).** With the 1.7B q8_0 at `--threads 4`, a render on a Galaxy Tab S9 takes 2.19 s per second of audio against 2.40, and the predictor's frame on a Galaxy Z Fold5 takes 57 ms against 67. The audio is byte-identical to a 4-thread run. Elsewhere the default stays `load.threads`: on a desktop x86 CPU one thread made the predictor 3x slower. `--subtalker-threads 4` restores the old behaviour on Android.

### Fixed

- **On Android, a chunk longer than the GPU codec decoder's file no longer fails the read.** The default LiteRT export decodes at most 192 frames (about 16 s); a longer chunk now decodes whole on ggml's decoder, which is loaded the first time it is needed and kept, with one warning naming both frame counts. On a Galaxy Tab S9 a 154-character text gave a 241-frame chunk, and the whole read had failed. The longer chunk's audio is ggml's, the same as an all-ggml read; shorter chunks stay on the GPU ([#869](https://github.com/dandelion-love/ggtts/issues/869)).
- **Adaptive buffering waits for real audio before it starts its clock.** An empty audio callback no longer starts adaptive output or records the first sample. A late acknowledgment of the final sentence boundary no longer counts toward the next buffer deadline, which had released the wait at once.
- **On a Galaxy Tab S9 the Flutter app no longer runs out of memory on its first read with the GPU codec decoder.** The app had never declared the vendor OpenCL library, so LiteRT fell back to its OpenGL delegate, whose GPU memory grew from 1.19 GB to 5.39 GB over a story read until Android ended the app; the app now declares it, and the same read holds 2.74 GB on OpenCL. The first read after "Download model" also no longer reloads the prepared engine: a read that needs no network takes the prepared model's `offline` value, and any later reload logs the keys that caused it.

## v0.1.0 (2026-12-03)

The first stable release includes the changes through v0.1.0-rc.18 and the earlier release notes.

- The Flutter reader retains completed drafts, imports EPUB, can reuse a prepared model, and offers opt-in frame streaming for all planned Qwen3-TTS chunks. Frame output is provisional and is not redrawn or edge-trimmed.
- Optional adaptive reader buffering uses generation-rate observations and planned sentence boundaries when available. Its software gate can trade startup or refill latency for reserve; it does not guarantee uninterrupted or audible playback.
- Android offers the LiteRT CPU codec decoder as an explicit option; ggml remains the default. LiteRT codec decoding does not support the carried decoder used by frame streaming. The LiteRT GPU runtime is refused in this release.
- C boundary streaming can report committed planned sentence and paragraph boundaries with text offsets alongside PCM. Qwen's optional code-predictor thread setting leaves the default unchanged.

## v0.1.0-rc.18 (2026-12-03)

### Added

- **Stream all planned Qwen3-TTS chunks by frame:** `render.stream_unit` `frame_all` opts a sequential raw stream into provisional frame output for every chunk. These chunks are not redrawn or edge-trimmed; unsupported engines and incompatible modes are refused. The Flutter reader can save the choice. The LiteRT codec cannot run the carried decoder required by frame streaming and refuses that combination.
- **Opt-in adaptive reader buffering:** a positive `output.adaptive_buffer_ms` configures a bounded software gate; zero or absent leaves it off. It uses generation-rate observations and planned sentence boundaries when available. Waiting can trade latency for reserve, but does not guarantee uninterrupted or audible playback. File rendering refuses the option.
- **C boundary streaming:** an additive cancellable raw stream can report committed planned sentence and paragraph boundaries and their text offsets alongside PCM.
- **Flutter reader improvements:** prepared models can stay resident between reads, completed drafts are retained, EPUB import is available, existing model files are offered on first run, and the reader shows software queue and audio-delivery timing with sampled frequency displays.
- **The Qwen3-TTS code predictor can run on fewer CPU threads than the rest: `load.subtalker_threads` (`--subtalker-threads N`), unset is `load.threads`.** The predictor step is about 190 small nodes, so on a phone the barrier per node across cores of different speeds costs more than the work. On a Galaxy Tab S9 with the 1.7B q8_0 at 4 threads, `--subtalker-threads 1` takes the predictor from 63 to 71 ms a frame to 52, and the whole render from 2.34 to 2.73 s per second of audio to 2.16 to 2.23, with byte-identical audio. 2 threads is no faster than 4. The talker step and the decoder keep `load.threads`; the value is capped at it. The default is unchanged.
- **The Flutter app can choose the codec decoder runtime.** Settings' Decoder runtime lists `ggml` (the default) and the values the loaded engine reports in `capabilities.codec_runtimes`, and passes the choice as `load.codec_runtime` (with `load.codec_litert` for a LiteRT runtime) when the model loads. A change prepares the model again and is kept across restarts. A refused runtime shows the engine's error, which names the option, with a button to fall back to ggml. The model summary shows the decoder in use.

- **On Android the Qwen3-TTS codec decoder can run on Google's LiteRT: `load.codec_runtime` `litert-cpu` (`--codec-runtime litert-cpu --codec-litert FILE`).** `FILE` is the decoder exported to LiteRT (`scripts/litert/codec_export_shared.py`). On a Galaxy Z Fold5 the decoder takes about 0.8 s per second of audio against ggml's 1.2, with matching audio but not bit-identical (fp16 weights; parity `unmeasured`). The default stays `ggml`. The Android AAR, demo APK and Flutter APK now ship `libLiteRt.so` 2.4.1 with its licence notices, pinned by sha256; `capabilities` lists `litert-cpu` where it is built. `litert-gpu` is refused: its output is wrong on the phones measured. A missing library or decoder file is an error naming the option, never a fallback. LiteRT keeps its packed weights under the cache root's `litert/` (about 420 MB), which lowers peak memory by about 0.8 GB.
- **Speculative codebooks can verify a tree of drafts per pass: `load.subtalker_draft_tree` (`--subtalker-draft-tree FILE`), Qwen3-TTS only, off unless given.** The file lists candidate-rank paths (`{"nodes": [[0], [1], [0, 0], ...]}`). Each pass drafts the top candidates for every node, checks the whole tree in one code-predictor pass whose mask lets a node see only its ancestors, and draws each code with the default predictor's own uniform, descending while the code drawn is a drafted child. So the codes are exactly the default's, unlike the sampled chain. It needs `load.subtalker_speculate` above 1 and replaces its chain. On the models measured it yields fewer codes per pass than its node count suggests, because the sub-talker's distribution is flat (see `crates/ggtts-qwen3-tts/records/draft-tree-acceptance.log`); no speed is claimed.
- **A draft tree may be sampled: `{"branching": [4, 1, 1]}` in the `load.subtalker_draft_tree` file.** Each node gets that many drafts sampled from the drafter, accepted by multi-round speculative sampling against the residual, so the codes are drawn from the default's distribution, as the chain's are. Offline it yields about 1.95 codes per pass at 16 nodes and 2.0 at 32 on the models measured, against the sampled chain's 1.49; no speed is claimed.
- **Drafter offsets may be a constant per-distance offset** (`draft.{j}.{d}.bias`), the drafter of position-aware RVQ speculation (arXiv 2609.37007). The `draft_tree` example trains one from `cp_dump` output, measures codes per pass for chains and trees offline, and records a talker's `head_probe` in an older offsets file.
- **Profiling and export tools for the code predictor and a LiteRT talker, with no speed gain found.** `crates/ggtts-qwen3-tts/examples/cp_profile.rs` times one code-predictor frame, `crates/ggtts-qwen3-tts/scripts/cp_requant.py` requantizes its matrices, `scripts/litert/talker_export.py` exports the talker (fp16, int8, int4 b32) with a `--check` parity check, and `android/litert-bench` gains opt-in `cycle`, `warm`, `xnnflags` and `wcache` extras. Measured on a Galaxy Tab S9 and Z Fold5, speculative codebooks (K=4, K=8, an 8-row tree) do not beat one ggml row on either device. On the Tab S9, no tested LiteRT 0.6B talker beats ggml q8_0; only fp16 matches torch, and it is slower. Nothing in the engine changes.

### Changed

- **Flutter Android playback uses controlled AudioTrack output** with lifecycle and route tracking. Adaptive track-head observations are bounded software progress, not proof of continuous routing or audible presentation. Terminal adaptive metrics are labelled as last observed.
- **Qwen3-TTS code-predictor KV capacity grows from 16 to 80 rows**, including with speculation off, changing memory allocation. Speculative sampler distribution guarantees apply to finite inputs.

### Fixed

- **Adaptive generation timing and stale estimates:** ABI 11 excludes first-output setup from the rate clock, and stale rate confidence is cleared before a late PCM arrival. An ABI 10 library retains the older timing limitation.
- **Qwen reads can reuse a prepared session after Stop** when recovery succeeds; callback, output and cleanup failures remain visible.
- **The LiteRT codec decoder file now decodes correctly on a phone GPU.** `scripts/litert/codec_export_shared.py` rewrites two parts of the graph by default, with the same function: the ConvNeXt layer scale is folded into a 1x1 conv, and the transformer gets attention masks with a finite masked value. LiteRT 2.4.1's GPU delegate computed both wrong on an Adreno 740: uncorrelated audio at 64 frames, -1.0 everywhere at 128 and 192. With the new file, the GPU at fp32 matches ggml as LiteRT's CPU does, 2.5 to 2.9x faster. `--no-gpu-fix` exports the old graph. Files exported before this decode the same as before on the CPU. ggtts does not decode on the GPU yet (`load.codec_runtime litert-gpu` is still refused).

## v0.1.0-rc.17 (2026-11-30)

### Added

- **The Qwen3-TTS step graphs are replayed, and CUDA graphs are on:** about 2.5x per CUDA frame, with identical output (#635).
- **The codec decoder can stream with carried state**, decoding each frame once: 4.5x less decoder work. It is opt-in; the prefix decoder stays the default (#597).
- **Speculative codebooks, an off-by-default load option on every front end.** The code predictor verifies drafted codebooks in one pass by rejection sampling. It is exact, but not faster on desktop CPU (#594, #627, #628).
- **A render can play its first chunk frame by frame: `render.stream_unit` `frame` (`--stream-unit frame`), Qwen3-TTS only.** By default (`chunk`) nothing is heard until the first chunk has been generated, decoded and judged. With `frame`, the first chunk's audio reaches the stream as its frames are decoded, about a second at a time, so on a raw stream (`--stream-raw`, as the Flutter app streams) first audio comes much sooner on a long first chunk. A levelled stream first writes when its hold is full (`--stream-level-seconds`, 5 s by default), so there `frame` gains only when the hold is short. That chunk is decoded by the carried-state frame decoder, which is close to the batch decode but not bit-identical, and because it is heard before it is judged it is never redrawn and its edge silence is not trimmed; later chunks are rendered as before. The CLI and shared bindings carry it; Flutter supports explicit opt-in; `ggtts-book` refuses it. Kitten-TTS 2 refuses it by name, and the capability statement lists `stream_units`.

- **Every release carries the Android files and the Flutter apps, built by the release workflow.** A tag now attaches the Android command line, AAR and native demo APK, the Flutter app for Android (arm64-v8a and x86_64) and for Windows (x64, zipped), each attested like the other archives. Until now the Android files were built locally and attached by hand, and the Flutter apps were not released. The release refuses to publish if any of them is missing.

## v0.1.0-rc.16 (2026-11-30)

### Added

- **Each Qwen3-TTS model chunks its text by its own profile, read from its GGUF header** (`qwen3-tts.model_size`), so a model given by path gets it too. A `0b6` model closes a chunk at every sentence end (`。！？`); the 1.7B chunks exactly as before. Two render options override it: `render.chunk_ceiling` (`--chunk-ceiling N`, at least 1) and `render.split_at_sentence_end` (`--split-at-sentence-end`, or `--no-split-at-sentence-end` for false). `ggtts-render --story` and the bindings take them; `--text`, `render.seed` and `ggtts-book` refuse them by name.
- **`render.scheduler` (`--scheduler`), the first render variant.** It names how a plan's chunks are run through the
  engine; `sequential`, the only value and the default, is how every render has always run, so no output changes. The
  options schema marks each variant value with its identity class (`x-ggtts-identity`, here `exact`), the provenance
  record names the scheduler that ran (`"scheduler": {"name": "sequential", "identity": "exact"}`), and the C ABI's
  capability statement lists the schedulers an engine runs (`schedulers`). Every front end carries it: `ggtts-render`,
  `ggtts-book`, and the C, Python and Kotlin bindings through their options documents.

### Changed

- **The timing report is `ggtts-timing/2` and the trace is `ggtts-trace/3`.** Both add the Qwen3-TTS frame-level
  component times: the talker prefill, each talker step, each code-predictor call and the predictor's prefill, each
  with its call count. The report's `components` fields are `null` on an engine without the component, and the report
  names the scheduler that ran (`scheduler`), as the provenance record does. The trace
  adds one `timing` line per measured component per draw, with `calls`. Readers accept `ggtts-timing/1` and
  `ggtts-trace/2`; `ggtts-trace/1` is no longer read, as `/2` announced. A reader that accepts only `/2` traces
  or `/1` timing reports must be updated.

### Fixed

- **Windows builds compile ggml optimized again.** The Windows archives through v0.1.0-rc.15 built ggml with no
  optimization level, because the build replaced CMake's `/O2 /Ob2` and newer CMake then writes optimization as
  disabled. On an i9-12900K the v0.1.0-rc.15 Windows CPU archive rendered the 1.7B model at RTF 11.6; the same commit
  built with the fix renders it at RTF 2.2, with the same frames. Linux and Android builds were not affected.

## v0.1.0-rc.15 (2026-11-29)

### Changed

- **Android arm64 picks ggml's CPU code for the phone at run time.** ggml now ships as shared libraries with its CPU
  backend in every Android variant (armv8.0 up to armv9.2), and the engine loads the fastest one the CPU can run when
  it starts, naming it once in the log (tag `ggtts`). Phones with dot product and int8 matrix instructions run the
  faster kernels, and every other arm64 phone still runs instead of stopping on an illegal instruction. On a Galaxy
  Z Fold5 the released 1.7B model went from RTF 5.53 to 3.20, with audio byte-identical to a build fixed to the same
  instructions. `GGTTS_CPU_VARIANT=<name>` forces a variant and is refused if the CPU cannot run it. An app or AAR now
  ships `libggml.so`, `libggml-base.so` and the variant libraries beside `libggtts_ffi.so`, about 7 MB in all.
- **Qwen3-TTS talker weights are repacked for ggml's ARM kernels** on arm64 CPUs with dot product: on the Fold5 about
  8% faster rendering (RTF 3.11 to 2.87 for the 1.7B) and 0.6 to 1.1 s more load time, with the same memory. The
  audio differs slightly from an unrepacked render, because the kernels sum in another order. `GGTTS_CPU_REPACK=0`
  turns it off. Desktop builds are unchanged.

### Fixed

- Android demo reports an audio-device write failure at the next chunk instead of waiting for the read to finish.
- Concurrent model downloads no longer remove one another's active temporary files during creation or publication.

- **Prepared voice JSON passed as a file descriptor is recognized by content**, so Android picked files no longer
  need a `.json` filename. Non-seekable descriptors and non-object JSON are refused.


### Added

- **Named models: `--model hk-cantonese-1.7b` (`load.model`) names a released model instead of a file**, and ggtts
  downloads, verifies and renders it as it does the default: the same per-user cache, sha256 check, `--offline` rule
  and report fields. `ggtts-render --models` lists every name with its engine, size, licence, whether it is cached,
  and which is the default. A name works wherever `load.model` does (the command line, `ggtts-book`, an options
  document, the C ABI, Python and Kotlin), and a name ggtts does not know is refused, listing the names it does. A
  value with a path separator or a `.gguf` ending is a path as before, and a local file named like a model is given
  as `./NAME`. The table is `ggtts_models::RELEASES`; a new release is one entry.

- **Declared voice metadata:** a shared reader recognizes language tags and display names in model GGUFs and prepared voice JSON. Kitten conversion and preparation accept optional `--language` and `--name`; `ggtts-gguf-voices` writes per-speaker metadata to a new talker GGUF while preserving tensor data. Missing declarations remain absent. See `docs/voice-keys.md`.

- **`ggtts-render --codes FILE` (`observe.codes`) writes every kept chunk's codec tokens**, all codebooks (16 on
  Qwen3-TTS), one `ggtts-codes/1` JSON line per chunk, on `--text` and `--story` alike and on every device. Writing
  them changes no sample. A line holds the `frames`, `codebooks` and `codes` keys the Qwen3-TTS decode example reads,
  so a chunk can be decoded again on its own (`docs/codes.md`). `ggtts-book` and the bindings refuse it: they write
  no codes file.
- **`ggtts-render --story` and `ggtts-book render` take `--edge-s X`** (`render.edge_s`): the seconds of silence kept
  at each edge of a chunk, which the bindings already took in an options document. **`ggtts-render --story` takes
  `--seed-salt S`** (`render.seed_salt`), the salt each binding's seed already was, so a story's seeds can be moved
  together from the command line. `--text` refuses both: it renders at `--seed` and keeps its draw whole. A book
  keeps its seeds from `--seed-root`, and records its edge in each chapter manifest: a chapter resumed under
  another `--edge-s` is rendered again, its manifest refused naming the edge.
- **A binding renders one chunk at an exact seed: `render.seed` in a render document** (the C ABI's
  `ggtts_render_opts`, Python's `options=`, Kotlin's `options`). The text is one chunk, drawn once at that seed and
  kept whole, as `ggtts-render --text TEXT --seed S` renders it, so the samples are the same, and a caller that loaded
  the engine once pays no process, model load or hash per chunk. `render.seed` was refused in a render document
  before; it is refused with `seed_salt` (the render call's own seed), `redraw` or `edge_s`, and in a load document,
  each under `render.seed`, and an empty text under `render.text`.
- **A steering scale per layer: `--steer-scales` (`render.steer_scales`).** One scale per layer of `--steer-layers`,
  in its order, so a file of unit-length directions can carry the per-layer push lengths that unit-vector steering
  methods use; at `s × |v_L|` it renders what `--steer-scale s` renders over the unnormalised vectors. Every front
  end that takes steering takes it. It is refused when its length differs from `--steer-layers`, when a value is not
  finite, without `--steer-layers`, and together with `--steer-scale`. A render with it records `scales` in place of
  `scale` in its `steer` record (the trace header, the timing and duration reports, a book's manifest); the three
  schemas allow it, within their format versions.

## v0.1.0-rc.13 (2026-11-15)

This pre-release is cut from `rc`. Its CUDA promotion gate (`scripts/rc_gate.sh`) has not run yet; the CPU checks in CI passed.

### Added

- **Qwen3-TTS's sampler settings, frame cap and language are options**: `--temperature`, `--top-k`, `--top-p`,
  `--repetition-penalty`, `--max-frames` and `--language` (`load.temperature` and the rest), with the reference CLI's
  meanings, and `--subtalker-temperature`, `--subtalker-top-k` and `--subtalker-top-p` for the code predictor, which
  otherwise samples with the talker's settings. Unset, each is the value every render had before (0.9, 50, 1.0, 1.05,
  1200 frames, `zh`), so a render without them is unchanged. A temperature at or below 0, or a top-k of 1 (talker or
  sub-talker), is greedy decoding and is refused, since greedy decoding does not terminate on this model. `ggtts-render`, `ggtts-book` and the load documents
  of the C ABI, Python (`options=`) and Kotlin (`options`) take them; Kitten-TTS 2 refuses each by its key. A render given any records them as `sampling` in its
  record, trace header, timing and duration reports, and a book's manifests, so a resume under other settings
  renders the chapter again. The capability statement (`ggtts_capabilities`) gains `sampler`.
- **A model file can be given as an open descriptor, `/proc/self/fd/<n>`.** Every front end's model, codec and
  voice paths take that form, and the engine reads through descriptor `n` without reopening the path. This is how an
  Android app hands over a file the user picked with the system picker: reopening the path fails with "Permission
  denied" for an app without a storage permission. Any other path opens as before. The Android demo uses it to load
  voices from a folder chosen once (⋮ "Choose a models folder…") in place, with no copy.
- **`--steer` takes an `https://` URL or `hf://<owner>/<repo>[@<revision>]/<path>`, downloaded once into the
  cache.** A published steering preset renders in one command, with no separate download. The file goes into the same per-user cache as the model files
  (`GGTTS_CACHE_DIR`, or `load.cache_dir`), at `urls/<sha256 of the URL>/<file name>`, and later runs reuse it.
  `URL#sha256=<hex>` pins it, refusing a file whose sha256 differs, and the log names the sha256 either way.
  `--offline` refuses a URL that is not cached yet, naming it. It is the options table's `render.steer`, so
  ggtts-book and every binding take the URL too. A local path is unchanged.
- **The Android demo and its system TTS engine carry the options document.** The app's request, its saved voices and
  its render calls are one options document, handed to the Kotlin binding as `options`. Any option the binding takes
  (a style instruction, steering, an edge, redraws, a levelled stream) now reaches the app and the system engine with
  no new field in either. The screen's choices are values in that document: the files, the speaker and the threads.
  The app still streams the raw pieces unless the document's `output` section says otherwise, and it still never
  downloads. Voices saved by an earlier version load as before and are saved as documents from then on. A saved voice
  the binding refuses is reported unusable rather than dropped. The system engine logs one line when a client asks
  for a speech rate or pitch, since ggtts has neither.

- **A stream through an options document is levelled by default, as `ggtts-render --stream` is.** The C ABI's
  `ggtts_render_opts` with a callback, Python's `render_stream` and `stream` with `options=`, and Kotlin's
  `renderStream` with `options` now hand each piece levelled by one gain from the first 5 s of audio
  (`output.stream_level_seconds` changes the hold). That is the stream to play: the same text and seed give
  `ggtts-render --stream`'s samples. `{"output": {"stream": "raw"}}` or `"stream_raw": true` gives the pieces before
  the level step, as before. Nothing existing changes: `ggtts_render_stream`, and the Python and Kotlin stream calls
  without options, still stream the unlevelled pieces, and a raw document gives the same pieces it gave. In C, a
  callback with no `output.stream`, which was refused, now streams levelled.
- **Python and Kotlin read the options schema and an engine's capabilities from the library**, as the C ABI does
  since version 5. Python: `ggtts.options_schema()` and `TTS.capabilities()`, each a dict. Kotlin:
  `Ggtts.optionsSchema()` and `Ggtts.capabilities()`, each JSON. Both come from the same shared pieces as
  `ggtts_options_schema` and `ggtts_capabilities`, so every front end states the same thing, and neither binding ships
  a schema file. A refused option's key was already on Python's `OptionError.key` and Kotlin's `GgttsException.key`.
- **Kotlin takes every option through one parameter, `options`.** `Ggtts.load(options = ...)` takes a load document,
  and `render(text, options = ...)` and `renderStream(text, options = ...)` a render document laid over the load's
  defaults: steering, `edge_s`, `redraw` and a per-render instruction. It is the C ABI's document, as a JSON string
  over JNI. A refusal throws `GgttsException` with `ERR_ARG`, and the new `GgttsException.key` is the refused
  option's schema key, read from `ggtts_last_error_key`; the trace (no file sink a phone user can read) and
  `load.device` (CPU only) are refused by key. The `load` parameters keep working beside a document, and a value
  given both ways is refused, naming both. `render` and `renderStream` take `seed: Long? = null` (the seed salt,
  `DEFAULT_SEED` when not given) and `load` takes nullable `engine`, `threads` and `allowDownload` with the same
  defaults as before; the old signatures stay in the class, hidden from source, so compiled code still links. A call
  without `options` renders the same samples as before.
- **Python takes every option through one argument, `options=`.** `ggtts.load(options=...)` takes a load document
  (the `load` section, `cache_dir` included, and `render` defaults), and `render`, `render_stream` and `stream` take a
  render document laid over those defaults: steering, `edge_s`, `redraw`, a per-render instruction and a trace. A
  document is a dict or a JSON string, read and checked by the C ABI's own document code. A refused option is the new
  `ggtts.OptionError`, a `GgttsError` and a `ValueError`, whose `key` is the option's schema key (`render.steer`); a
  value given both as an argument and in the document is refused, naming both. `seed` on a render is documented as
  the seed salt it already was (`render.seed_salt`). The arguments `engine`, `device` and `offline` now default to
  None (not given), which loads exactly what their old defaults did, and a setting refused by its key (a speaker on
  an engine that has none) is now an `OptionError`, still a `GgttsError` with the same code and message. A call
  without `options` renders the same samples as before.
- **`--kitten-full-head` (`load.kitten_full_head`) is an option of the table**, with `GGTTS_KITTEN_FULL_HEAD` as its
  environment spelling, for `ggtts-render` and `ggtts-book render`. It makes Kitten-TTS 2 compute its whole output
  head, as `GGTTS_KITTEN_FULL_HEAD=1` did, and the audio is unchanged by the move. When it is on, the trace header and
  the timing and duration reports carry `"kitten_full_head": true` (added within ggtts-trace/2, ggtts-timing/1 and
  ggtts-duration/1), and a book's chapter manifests record it, so a resume with the other head is refused. On qwen3-tts
  and fake, the variable exported in the environment is ignored with one warning and listed as ignored in the record;
  the flag, or the key in an options document, is refused. Through `ggtts-render` and `ggtts-book` the variable takes
  the table's boolean spellings (`1`, `true`, `0`, `false`) and refuses any other value; the bindings take no option
  for it, and their engine still reads exactly `1` from the environment. A C ABI load document that gives
  `load.kitten_full_head` is refused. The C ABI capability statement (`ggtts_capabilities`) gains `full_head`.

- **The C ABI states its options and an engine's capabilities, and names a refused option (version 5).**
  `ggtts_options_schema()` returns the options schema built into the library (`schemas/ggtts-options-1.schema.json`
  byte for byte). `ggtts_capabilities(handle, &json)` returns a loaded engine's capability statement as JSON
  (`ggtts-capabilities/1`: instruction, steering, devices, hooks, step events, and the model's `speaker_names`),
  freed with `ggtts_string_free`. `ggtts_last_error_key()` is the schema key of the option a `GGTTS_ERR_ARG`
  refused (`render.steer`, or an unknown key itself), and NULL for any other error. Nothing existing changes.
  `Engine::speakers()` and `ggtts_core::capabilities::statement` are the shared pieces behind it.
- **`--judge asr-qwen,model=DIR` redraws a chunk whose read-back lost or repeated text**, for `ggtts-render
  --story` and `ggtts-book render`, from one shared option (`render.judge`). An ASR (a local Qwen3-ASR, run as
  one Python process per render) reads every draw the duration judge keeps back; a draw that lost a run of 4
  characters or more (`min_run=N`), or said one twice, is rejected and redrawn at the chunk's next seed, up to
  `--redraw`. CJK characters (folded to simplified) and numbers (by value) are compared. An ASR that dies or misses its deadline
  (`timeout=S`, 120 s per draw; `start_timeout=S`, 600 s to load) stops the render, which a rerun resumes. The trace records each reading in a new
  `read` event, and a book's chapter manifest in each chunk's `reads`. Off by default. It needs `--redraw N`, and is
  refused before anything is drawn when its ASR cannot start; `--text` and the bindings refuse it. When the ASR's Python lacks a package, the
  refusal names the missing module (`the model did not load (ModuleNotFoundError: qwen_asr)`). A trace with
  text verdicts replays, taking them as recorded.
- **A text judge in the `ggtts-core` library: `textjudge::TextJudge`.** It judges a draw for duration as before,
  then reads it back with a recogniser the caller supplies (`textjudge::Recogniser`) and rejects a draw that lost
  text (`lost-text`: a run of 4 characters or more, a quarter of a chunk of 8 or more, or 8 in a row lost or
  misread) or said a stretch twice (`repeated-text`, found through a misread character or a filler at the join).
  Both texts are compared as CJK characters folded to simplified with OpenCC's character table, vendored in the
  crate, and each number (written out, in digits or mixed, as in 3萬) as one token for its value, so 三百五十六
  read back as 356 is not lost text and a misheard number is one slip. A single misread or missing
  character is counted, not rejected. Known limits: the fold is many-to-one, so a swap between two traditional
  characters with one simplified form reads as correct; a chunk of fewer than 4 compared characters is never
  rejected; text with no CJK characters or numbers has nothing to compare; a number of any length weighs one token,
  so a dropped number, however long (a phone number), is one lost token and the draw is kept, and a number said
  twice reads as one misread number. No front end uses it yet, and every render is unchanged; `ggtts-trace/2` allows the two new verdicts.
- **The C ABI takes options documents (ABI version 4): `ggtts_load_opts(json, &handle)` and
  `ggtts_render_opts(handle, text, json, on_piece, user, &pcm, &len, &rate)`.** Every option of the shared options
  table reaches C as JSON, so a new option needs no new struct field, function or ABI version. A render document
  takes the seed salt, an instruction, steering, redraws, the edge trim and a trace file; `{"output": {"stream":
  "raw"}}` streams to `on_piece`. A malformed document, an unknown key, a load key in a render document and an option
  the engine does not support are `GGTTS_ERR_ARG` before anything renders. **`ggtts_settings` is frozen at version
  3**; the struct functions keep working unchanged and now render through the same path, sample for sample. See
  [docs/bindings/c.md](docs/bindings/c.md#options-documents).
- **One render entry point in the `ggtts-core` library: `pipeline::render_plan`.** It renders a plan with any trace
  level, tensor hooks and output (the whole read, or a stream raw or levelled) in one call, so combinations that had
  no function before, such as hooks with a stream, now work. It is built from a public step, `pipeline::render_chunk`,
  which renders one chunk (draws at the caller's seeds, the judge, redraws, edge trim) for a caller with its own plan.
  `render_story`, `render_story_traced`, `render_story_hooked` and `render_story_streamed` keep working unchanged, and
  no output changes. `RenderOptions` gains `trim` and `level` (both on by default, as before); code that builds it
  field by field instead of from `RenderOptions::for_profile` must set them. `ggtts-render --text` now renders
  through the same entry point, with both off, and its output is unchanged.
- **`ggtts-book render` takes `--instruction`, `--steer` (with `--steer-scale` and `--steer-layers`) and `--trace`
  (with `--trace-level`)**, meaning what they mean in `ggtts-render`: its flags are read by the shared options table,
  and every chunk is rendered by the core chunk step. A book rendered without them is byte-identical to before. Each
  chapter manifest records the instruction and steering, and a resume under different ones renders the chapter again,
  naming the difference. A manifest without the field reads as "no instruction, no steering"; a manifest written by
  another ggtts build is refused on its engine record, as before, so the chapter is rendered again.
- **`ggtts-book render --redraw N` redraws a chunk the judge rejects**, up to N times at the chunk's seeds for draws
  1, 2, ..., through the same judge as a story. Unset is the engine profile's (0 for `qwen3-tts`), so a book renders
  as before unless asked; at 0 the output and manifests are byte-identical. With redraws, each chunk's manifest entry
  records its kept draw, its draw count and the kept draw's verdict, and a resume at a different `--redraw` renders
  again only the chunks whose outcome the new setting changes. `--redraw` is the shared options table's spelling of
  `render.redraw`, so `ggtts-render --story --redraw N` takes it too and its usage names it.
- **`ggtts-book render` runs instruments**: `--instrument`, `--instruments`, `--require`, `--instrument-device`,
  `--on-instrument-error`, `--instrument-timeout`, `--report` and `--run`, meaning what they mean in `ggtts-render`.
  They run on each chapter FLAC not yet measured with the same settings, with one report per chapter beside it
  (`NNN-<chapter id>.report/`), and the render report gains each chapter's `instruments` entry and the book's
  `measurement`. An ASR instrument is given each chapter's own text as its reference. A `--require`d instrument
  that is not ok, or a chapter left unmeasured under `--require`, exits 3 with every chapter written. An unknown
  instrument, or a `reference_file` given for a book, is refused before anything is rendered. The instrument
  timeout is per chapter. A chapter's kept measurement is reused only while its FLAC, the settings and each
  instrument's version and program (a script's bytes) are unchanged, and a chapter after an aborted one keeps it.
  Without the flags a book renders exactly as before. The instrument run is one library call,
  `ggtts_instruments::options`, which `ggtts-render` now makes too; its reports and exit codes are unchanged.

### Changed

- **`ggtts-render --text --trace FILE` writes the `ggtts-trace/2` event stream on every engine**, as `--story` does:
  the header, `chunk_begin`, the engine's `step`s, `chunk_end` and `end`. Before, it reached only qwen3-tts, which
  wrote its older step-only file, and kitten-tts-2 and fake accepted it and wrote nothing. A `--trace` path that
  cannot be written is now an error on every engine, reported after the model loads; on kitten-tts-2 and fake it used
  to pass silently. `--trace-level` is taken with `--text` too: it needs only `--trace`, and its refusal reads
  "--trace-level requires --trace" on `--story` as well (it was "requires a story and --trace").
- **`ggtts-render --text --stream` is levelled by default**, as `--story`'s is. `--stream-raw` gives the decoded draw
  exactly, which is what `--text --stream` wrote before. The `--text` FLAC is unchanged: the decoded draw, with no
  level step. A `--text` timing report's `stream.preparation_ns` is now a number (it was null), and at
  `--log-level info` `--text` writes the `stream`, `stream_handoff` and `trace_sink` lines a story writes.
- **`ggtts-render --text --stream-level-seconds S` is refused**: `--text` is one chunk, which the stream levels by its
  own gain whatever the hold, so the option changed nothing.
- **An option an engine does not support is refused in one wording everywhere, under its schema key, before anything
  is loaded or drawn.** Each engine states what it supports (`Engine::capabilities`, `ggtts_core::capabilities`), and
  `ggtts-render`, the C ABI, Python and Kotlin refuse with the same text. The old and new wording:
  - a speaker: `--speaker is only supported by the qwen3-tts engine` (ggtts-render) and `a speaker is only supported
    by the qwen3-tts engine, not fake` (the bindings) are now `load.speaker: a speaker is only supported by the
    qwen3-tts engine, not fake`;
  - an instruction: `--instruction is only supported by the qwen3-tts engine` (ggtts-render) and `the fake engine
    takes no style instruction; only qwen3-tts custom_voice (1.7B) and voice_design checkpoints do` (the bindings) are
    now `render.instruction: the fake engine takes no style instruction, which is only supported by the qwen3-tts
    engine's custom_voice (1.7B) and voice_design checkpoints`. A Qwen3-TTS checkpoint that takes none keeps its own
    explanation, now after `render.instruction: `;
  - steering: `--steer is only supported by the qwen3-tts engine, not fake` is now `render.steer: the fake engine
    cannot apply steering, which is only supported by the qwen3-tts engine`;
  - a tensor hook asking for a value the engine does not export is refused before the first draw:
    `hooks: the kitten-tts-2 engine exports nothing to tensor hooks, and a hook wants logits`.

  `ggtts-render --engine fake --device cuda` is now refused (`load.device: the fake engine runs on cpu, not cuda`), as
  the bindings already refused it; the fake engine had ignored the device. Renders that were accepted before are
  unchanged.
- **`ggtts-book` refuses the options of the shared table it does not take by name, with the reason**: `--text`,
  `--story`, `--seed`, `--stream` and its settings, the timing and duration reports, the log settings and the
  instruments. An engine name the table does not list is refused as `load.engine` rather than "unknown engine", and
  `--threads` also takes the table's spelling `-j`.
- **`ggtts-render --text --redraw N` is refused** (`--redraw (render.redraw): --text renders one draw and keeps it;
  redraws are a story's (--story)`). It was accepted and did nothing: `--text` renders one draw.
- **`ggtts-book`'s public Rust API** (for a caller of the library, not the command):
  - `book_render_options` is removed; a book's options are read with the shared table (`ggtts_book::options::parse`);
  - `render::render_chunk` returns a `manifest::ChunkOutput` (the chunk file's bytes and the draws it made, with
    the kept draw's verdict) instead of the bytes alone;
  - `ChapterPlan` has a public `redraw` field, so a struct literal must set it;
  - `ChapterOutcome::Written` has a `rejudged` field, so an exhaustive pattern must name it or use `..`.

### Changed

- **`ggtts-render` reads its flags, `GGTTS_LOG_LEVEL`, `GGTTS_LOG_FORMAT` and `GGTTS_CACHE_DIR` through the options
  table** (`ggtts_core::options`), a flag winning over its variable as before. Its output, `--help` and reports are
  unchanged, and the refusals it had words for keep them. A few command lines it used to accept, or refuse later, are
  now refused as they are read, before any model file is touched:
  - `--threads` below 1;
  - an `--engine` other than `auto`, `qwen3-tts`, `kitten-tts-2` or `fake`;
  - a `--device` other than `cpu` or `cuda` for every engine (kitten-tts-2 rendered on the CPU for any value but
    `cuda`, the fake engine ignored it, and a build without engines never reached the check);
  - an empty `--run`, or an empty path for `--out`, `--model`, `--codec`, `--voice`, `--story`, `--stream`, `--trace`,
    `--report`, the reports or `--instruments`;
  - an `--on-instrument-error`, `--instrument-device` or `--instrument-timeout` value the instruments would refuse,
    even with no instrument asked for.

  An empty `GGTTS_LOG_LEVEL` or `GGTTS_LOG_FORMAT` is now unset rather than an error. `--stream-format raw` is still
  s16le.
- **The Android app says what it is for before anything technical**: it reads text aloud in Cantonese or English,
  on the phone only, slowly, and is not for screen readers. A fresh install also lists the steps to a first read.
  A test fails if the app gains the internet permission while the screen says it has none.
- **The Android app offers voices, not an engine and its files.** It reads what each file in its models directory is
  from the file itself (a GGUF's architecture, a talker's speaker names, a voice JSON's fields), lists the voices the
  files make, and selects the first complete one, so Speak works on opening. Files that make no voice yet are named
  with what they lack. The engine, file pickers, speaker and threads are under "Advanced", closed by default, and the
  adb extras still set them.
- **The Android app's screen puts typing and Speak first.** The voice, a multi-line text box and a filled Speak button
  come right under the title; the purpose paragraphs move under "About this app" and the Android-TTS check under
  "Advanced". While a read runs, a progress bar and a seconds count show until the first sound, with plain wording
  ("Preparing the voice", "Writing the first sentence"). The app follows the phone's dark mode on Android 10 and later.
- **The Android app is laid out as a reading screen.** A voice card opens a sheet of voices, each with its language,
  engine, size, time to first sound and a Sample button. The text sits in a card with Paste, Clear and a character
  count, and a player is docked at the bottom: Read aloud, then the stage, a progress bar, the seconds and Stop. Import,
  About and Advanced are in a ⋮ menu. `scripts/android_voice_samples.sh` makes each voice's sample with the app itself.
- **The Android app has an icon:** 粵 in Noto Sans HK (SIL Open Font License) on the app's light blue, as an adaptive
  icon with a monochrome layer, rendered by `scripts/android_icon.py`.
- **The Android app and its text-to-speech engine are named "ggtts Text-to-Speech"** in the launcher and in the phone's
  text-to-speech settings, where they were "ggtts demo" and "ggtts (on-device, slow)". The speed warning is unchanged
  on the app's screen before a load.
- **A Kitten-TTS 2 model whose token map names ids outside its vocabulary is refused when it loads,** with an error
  naming the `kitten.token_map` field and both numbers. Such a file used to load and could fail or misbehave later.
  For code using the engine crate directly: output-head rows set outside the head are now an error from the forward
  pass, where they used to fall back to the whole head.

### Fixed

- **The Android demo recovers from playback failures.** If the phone's audio output fails to start, it is released
  instead of held; if it refuses audio partway through, the read shows an error instead of reporting a finished read;
  and an error such as running out of memory during playback leaves the screen usable instead of busy until restart.
- **Stop in the Android demo is immediate and safe at any moment.** It no longer holds the screen for up to a second
  while playback winds down, a Stop pressed while the last chunk plays is reported as stopped rather than as a
  finished read, and a Stop pressed just as a read starts no longer lets its first chunk play on.


### Fixed

- **A Qwen3-TTS model given by path speaks with no speaker named.** The speaker is the model's default:
  `hk_cantonese_speaker` when it has one, otherwise the first of its speakers in alphabetical order (`hk_voice_343`
  for the released talkers, the same as the default model). It was always `hk_cantonese_speaker`, which the released
  talkers do not have, so `ggtts-render --model`, the C API, Python and the Android app failed without a speaker.

## v0.1.0-rc.12 (2026-11-13)

### Added

- **An Android library (AAR) and a demo app, built in CI.** `android/` is a Gradle project, and
  `scripts/android_build.sh app OUT_DIR` builds it. It writes `ggtts.aar`, which holds the Kotlin binding,
  `libggtts_ffi.so` for arm64-v8a with `libc++_shared.so`, and under `META-INF/ggtts/` the licence notices and a build
  record (`BUILDINFO.json`: version, commit, ggml pin, features, ABI, minimum SDK). It also writes a one-screen demo
  app that speaks a line with either engine from model files you supply, and the library's unstripped copy for crash
  symbols. No model ships in either. The `android-arm64` CI job uploads all three. See
  [android/README.md](android/README.md).
- `licenses/android-crates.txt`: the licences of the Rust crates linked into the Android library, generated and
  checked by `scripts/third_party_notices.py --check-android`.
- **The Android demo plays a line as it renders.** Each chunk plays as soon as it is made, so first audio comes after
  one chunk instead of the whole line. Stop ends both the playback and the rendering, the screen shows progress, and a
  menu picks 2, 4, 6 or 8 CPU threads (4 by default).
- **The Android demo says what each engine costs before loading it:** the model size, the memory it peaked at on a
  phone, the wait for first audio, and that it is too slow for a screen reader. When free memory is below an engine's
  measured peak, the first Speak warns instead of loading; a second Speak loads it anyway.
- **ggtts can be Android's text-to-speech engine.** The demo app registers a system TTS engine (`TextToSpeechService`)
  that other apps can pick in the phone's settings: Hong Kong Cantonese with Qwen3-TTS and US English with Kitten-TTS 2,
  from the model files of the demo's last finished Speak. It streams each chunk to the platform as it is made, and
  declares its voices as very high latency (first audio takes tens of seconds), so it is not meant for screen readers.
- **An Android read outlives its screen.** Leave the demo during a read and it goes on in a foreground media-playback
  service, whose notification shows progress and has Stop; the app asks for the notification permission at the first
  Speak on Android 13 and later. The screen and the system TTS engine share one loaded engine, kept between reads: one
  of them reads at a time, the other is refused rather than load a second model, and Android's memory trims release it
  only when neither is reading.
- **`ggtts-book inspect` reads an EPUB into chapters.** A new crate and binary, `ggtts-book`, a layer on top of
  the engines. It reads the container, the package's metadata and spine, and the table of contents (the EPUB 3 nav
  document, else the EPUB 2 NCX, else the spine), and turns each chapter's XHTML into headings and paragraphs.
  Nested tables of contents keep their depth, a chapter split across files is one chapter, and front and back
  matter (cover, title page, copyright, contents, index, colophon) is kept and marked skippable. `inspect` prints
  the chapter model as JSON (`ggtts-book-chapters/1`). A DRM-protected book is refused, never decrypted or
  stripped; so are a file that is not a zip, a missing or malformed `container.xml`, and a spine item whose file
  is absent, each with its own error code. A book is read under limits: 64 MiB per entry, 256 MiB for the whole
  book (`book-too-large`), and 256 levels of element nesting, so a zip bomb or a deeply nested document is refused
  with a named error rather than exhausting memory or the stack. Entities count against that budget as they
  expand. `ggtts-book` is not yet in the release archives: build it with `cargo build --release -p ggtts-book`.
  See `docs/book.md`.
- **An exponent in a book is read.** `ggtts-book` drops a superscript only when it is a note marker: it links
  somewhere, or holds only digits or note symbols after punctuation or a space. `mc<sup>2</sup>` keeps its 2, and
  after a digit the exponent is marked so it does not run into the number (`10<sup>6</sup>` reads `10^6`).
- **A space an author wrote between CJK characters is kept.** `第一章 退潮` keeps its space; only a line break
  from the source's formatting between two CJK characters is dropped.
- **`ggtts-book inspect` plans every chunk and its seed.** Chapters are chunked by ggtts's own story chunker at
  the engine profile's ceiling (`--engine`, default `qwen3-tts`), and each chunk gets a seed derived from the
  seed root (`--seed-root`, default `20260905`), the book's identifier, the chapter, paragraph, chunk and draw,
  and the SHA-256 of its text (key `ggtts-book-seed/1`), so any chunk can be rendered alone. The library adds a
  per-chapter manifest (`ggtts-book-manifest/1`), written atomically and checksummed, from which a killed
  render resumes without redoing a finished chunk; a truncated, edited or mismatched manifest is refused and the
  chapter re-planned.
- **`ggtts-book render --engine fake` renders a book end to end.** Each chapter that is not front or back matter
  is rendered chunk by chunk at its planned seeds through one engine, stored per chunk with its manifest, then
  joined with the profile's pauses, levelled, and written as one FLAC per chapter. A stopped render resumes on
  the next run with the same `--out`, rendering only what was left. A resumed chapter can match an uninterrupted
  one byte for byte only on the same platform and build with the same `--threads`, and with an engine whose output
  does not depend on what it rendered earlier in the process. With Qwen3-TTS on CPU it was observed byte-identical
  at kill points 1, 4 and 6 of 13 chunks (see `docs/book.md`). `--engine fake` (no model) runs the whole path without a model.
- **`ggtts-book render` renders with the real engines, loaded once per book.** `--engine qwen3-tts` (now the
  default, as for `ggtts-render`) or `kitten-tts-2`, with `ggtts-render`'s model flags (`--model`, `--codec`,
  `--voice`, `--speaker`, `--device`, `--threads`, `--offline`) and its pinned default model files, in a build with
  the `ggml` feature. A new crate, `ggtts-load`, loads an engine by name with those rules. Every chapter manifest
  records the engine's provenance (family, backend, profile, model SHA-256s, speaker, ggtts build) and each
  chunk's render time; a resume with another engine re-renders the chapter rather than mixing two renders. An
  output directory holding another book is refused.
- **`ggtts-book export DIR --out BOOK.flac` joins a rendered book into one chaptered FLAC.** The chapters'
  own samples, 2 s apart, with a chapter mark per chapter as Vorbis comments (`CHAPTER001`,
  `CHAPTER001NAME`), which mpv and VLC read; written a block at a time, byte-identical for the same render. It
  exports exactly the chapters the last render planned, and checks each chapter file against the SHA-256 its
  manifest recorded. An unfinished render, a changed chapter file, or one that mixes seed roots, engines or books,
  is refused naming the chapter. Each chapter FLAC
  now carries `TITLE`, `ALBUM`, `ARTIST` and `TRACKNUMBER` tags, and `render --include-skippable` renders the
  front and back matter too.
- **`ggtts-book export --out BOOK.m4b` writes an audiobook for audiobook apps.** Lossless ALAC with a chapter
  track and a `chpl` chapter list, and the book's title and authors; the same samples as the `.flac` export. The
  container follows the extension; any other is refused.

### Changed

- **The Android demo's adb extras take only file names in its models directory.** `model`, `codec` and `voice` used to
  accept any path, from any app (the activity is exported), and a path used for a finished read was saved as the system
  TTS engine's model. A path, or a name with `/` or `..`, is now refused, and the whole intent with it, `speak`
  included. Only debug builds read these extras.
- **Kitten-TTS 2 computes its output head only for the tokens a step can keep** (from the first end token to the end of
  the vocabulary: the end, audio and following special tokens, 6,571 of the 158,241 rows), and gives every other token
  the lowest finite score, when the sampler's top-k is on and at most 50 and its top-p is below 1 (the defaults). On a
  test set of 22 lines with both language models no other token reached the top-k set and the tokens are identical; a
  step is 1.14x to 1.21x faster on desktop CPU and about 1.2x on a Galaxy Z Fold5. Outside those settings, or with
  `GGTTS_KITTEN_FULL_HEAD=1`, the whole head is computed. `ggtts-render`'s report names the head each render ran, in the
  engine's backend string (`output head rows A..B` or `whole output head`). The Python binding's `info` reads that
  string once, when the engine loads, and the C ABI's names the head only after a first render.
- **The Android demo states peak memory in bytes, as it compares them.** Its figures read the kernel's KiB as 1000
  bytes: Kitten-TTS 2 peaks at 3.78 GB, not 3.70, and Qwen3-TTS at 3.00 GB, not 2.93, so the low-memory warning now
  comes at the right point.
- **The CPU thread count is capped at the CPUs the process may use, checked before each graph.** Asking for more threads
  than CPUs no longer stalls: ggml's threads wait for each other, so on an Android phone whose app is moved to three
  cores when it leaves the screen, four threads did not finish a line in 400 s that three rendered in 87 s. The count is
  re-read at most every 100 ms; the first time it lowers your count, ggtts says so once on stderr. The output is the
  same at any count. On Linux and Android the cap follows affinity masks, cpusets and cgroup quotas; on Windows it sees
  only the number of logical processors, so affinity and job objects are not honoured there. `--threads`, and `threads`
  in the bindings, still mean the count asked for, and a value of 0 or less is treated as before. Kitten-TTS 2's bench
  JSON records the count asked for, not the count run.
- **Android builds are aligned for 16 KB pages.** `libggtts_ffi.so` and the Android `ggtts-render` link with
  `-z max-page-size=16384`. With 4 KB alignment, Android 15 and later flag the library on a device, and a 16 KB-page
  device refuses it. `scripts/android_build.sh` refuses a library aligned below 16 KB.
- `scripts/android_build.sh build` now ends by building the AAR and the demo app, so it needs a JDK 17 to 23 and the
  Android SDK as well as the NDK.

## v0.1.0-rc.11 (2026-11-12)

### Added

- **`ggtts-kitten-convert --layout tq1_0` writes an exact `TQ1_0` Kitten-TTS 2 GGUF**
  ([#200](https://github.com/dandelion-love/ggtts/issues/200)). The layout is `tq1_0-pad128`: each stock `TQ1_0`
  block holds one 128-weight group and 128 zero trits, with the group's own scale, so every trit and every scale of
  the source survives. The readback check verifies it as it does `q4_0` and `tq2_0`, and `--verify` checks an
  existing one. The 196 ternary matrices take 3.375 bits a weight, about 595 MB against 793 MB for `Q4_0`. `Q4_0`
  stays the default: on the CPU the padded `TQ1_0` product is bit-identical to padded `TQ2_0`'s, which misses the
  ternary parity bar that `Q4_0` passes. On CUDA every layout is held as the same exact f16. The engine and
  `ggtts-render` load the new layout on the CPU and on CUDA. Files in the older 256-weight `tq1_0-256-experimental`
  layout still load; that layout gives two 128-weight groups one scale, which is lossy for this model, and the
  converter refuses to write it.
- **Steering: `ggtts-render --steer FILE` adds vectors to the Qwen3-TTS talker's hidden state.** The file is
  safetensors with one F32 vector per talker layer, named `talker.layer.<i>`, each of the talker's hidden size.
  Each vector, times `--steer-scale X` (default 1.0), is added at the output of its layer, after the layer's residual
  add, at every position of the prompt and of every generated frame: what a PyTorch forward hook on the layer's
  output does. `--steer-layers 23,24,25` applies only those layers of the file (default: every layer in it). The
  code predictor is not steered. A render without `--steer` is the same render as before, and its graph has no
  steering node. A file that is not readable, a tensor with another name or dtype, a tensor named twice, a value that
  is not finite, a vector of the wrong length, a layer out of range, a layer list naming a layer the file does not
  hold or naming one twice, a scale that is not finite in f32 or makes a scaled value overflow f32, `--steer-scale` or
  `--steer-layers` without `--steer`, and `--steer` with any engine but `qwen3-tts`, are each refused before anything
  is rendered. Steering is a request input, not an instrument: it does not go through
  the hooks, and the trace-identity check still holds on a steered render. See [docs/steering.md](docs/steering.md).
- **A steered render says so in every record it writes.** The trace header, the timing and duration reports and the
  instruments' `report.json` gain an optional `steer` object: the steering file's sha256, the layers applied and the
  scale. An unsteered render writes none. The field is added within `ggtts-trace/2`, `ggtts-timing/1`,
  `ggtts-duration/1` and `ggtts-report/2`, as `instruction` and `models` were: a document without it is still valid.
  Replay refuses a steered trace unless it is given the same steering.
- **The C and Kotlin binding find the default model, and the C ABI can render on the GPU.** The C ABI is now
  version 3: `ggtts_settings` gains three trailing fields, `device`, `cache_dir` and `allow_download`
  (`GGTTS_SETTINGS_INIT` sets them to NULL, NULL and 0). With engine `qwen3-tts` and no model or codec path,
  `ggtts_load_with` loads the default model `ggtts-render` uses, from the same cache, verified against the same
  sha256, with its default speaker `hk_voice_343` when no speaker is given
  ([#164](https://github.com/dandelion-love/ggtts/issues/164)). It downloads a missing file only when
  `allow_download` is 1; otherwise the error (`GGTTS_ERR_ENGINE`) names the file and its URL. `device = "cuda"`
  renders Qwen3-TTS on the GPU in a library built with `ggtts-ffi`'s new `cuda` feature (Kitten-TTS 2 takes the same
  setting, but its CUDA path through the C ABI is not yet tested); a library
  without it refuses with `GGTTS_ERR_ENGINE` before reading any file, and an unknown device is `GGTTS_ERR_ARG`
  ([#167](https://github.com/dandelion-love/ggtts/issues/167)). The archives' C library is the CPU build, so it
  refuses `cuda`. In Kotlin, `Ggtts.load` takes `cacheDir` and `allowDownload`; it has no device, because Android has
  no GPU backend. Existing callers are unchanged: `ggtts_load`, NULL settings and a struct from the version-2 header
  load the paths they give, on the CPU, as before, and the seven-parameter Kotlin `Ggtts.load` stays in the compiled
  class and loads as it did. The library now links the same HTTPS client as `ggtts-render` (ureq with rustls), used
  only when a download is allowed.
- **The release archives ship the C library and `ggtts.h`.** Until now the C ABI (and with it
  `ggtts_load_with` and `ggtts_abi_version`) could only be had by building from source. Every archive now has
  `include/ggtts.h` and the library in `lib/`: `libggtts_ffi.so` in the Linux CPU and CUDA archives, and
  `ggtts_ffi.dll` with its MSVC import library `ggtts_ffi.dll.lib` in the Windows archive. The library carries the
  same engines as `ggtts-render` and renders on the CPU, including in the CUDA archive, whose library is the CPU
  build and loads without the NVIDIA driver. It exports the C ABI only, not the JNI entry points. `BUILDINFO.json`
  lists it under `"libraries"`, and the Linux library is held to the same Ubuntu 22.04 glibc floor as the binaries.
  Where the files are and how to link them: the README's "The C library" section.
- **The CUDA archive runs on T4, A100 and H100 class GPUs.** It carried code for compute capabilities 8.6 and 8.9
  only; it now carries machine code for 7.5, 8.0, 8.6, 8.9 and 9.0, and PTX for 9.0 so a newer GPU can compile it
  on first use. `BUILDINFO.json` lists them as `cuda_architectures` and the new `cuda_ptx`. The archive is larger;
  the README lists the supported GPUs.
- **Every archive is smoked before it is published, and the published release is checked.** The release renders one
  Qwen3-TTS line with `--speaker hk_voice_343` and the default model from the Linux CPU archive (on Ubuntu 22.04 and
  in a bare `ubuntu:22.04` container with only `libgomp1`) and the Windows archive, checks that an unknown speaker
  is refused and that `--version` names the tag's commit, and holds each archive to the sha256 its build recorded.
  Only then are the archives attested and published; afterwards the release downloads them and checks their sha256
  and attestations.
- **A Python binding: `import ggtts`.** `crates/ggtts-py` (PyO3, an abi3 wheel for Python 3.9 and later, built
  with maturin) loads Qwen3-TTS and Kitten-TTS 2 with the settings of `ggtts_load_with` (a speaker, a style
  instruction) and a device (`cpu` or `cuda`), and with no model loads the default model as `ggtts-render` does,
  with an `offline` mode. `TTS.render` returns float32 samples (a numpy array when numpy is installed, else an
  `array.array`, or the bytes) and their rate, `Audio.write_flac` writes FLAC with the library's writer, and
  `TTS.stream` (or `render_stream` with a callback) yields the chunks in order and can be stopped. An invalid
  argument or a refusal raises `ggtts.GgttsError` with the C-ABI's `code` and the `message`; a panic is caught and
  raised as `ERR_PANIC`, and the GIL is released while an engine loads and renders. It is not on PyPI.
- **Every release ships the Python wheels** beside the archives, attested like them:
  `ggtts-<version>-cp39-abi3-manylinux_2_35_x86_64.whl` (Linux x86_64; Ubuntu 22.04 / glibc 2.35 or later, the
  archives' floor) and `ggtts-<version>-cp39-abi3-win_amd64.whl` (Windows x86_64), one wheel each for every Python
  from 3.9. `<version>` is the tag's (`v0.1.0-rc.11` is `0.1.0rc11`), and `ggtts.VERSION` is the tag. Install one with
  `pip install <file>.whl`; numpy is optional. The wheel carries the engines (Qwen3-TTS and Kitten-TTS 2) and its
  licence notices in `ggtts/licenses/`; the Linux wheel bundles the GNU OpenMP runtime (libgomp) and its licence.
  Before publishing, each wheel is installed into a clean venv and renders a line, and on Linux one real Qwen3-TTS
  line from the default model.

### Changed

- **Release notes are this file's section for the tag.** A release page now carries what changed in that release,
  followed by the build provenance (the commit and how to verify an archive); until now it carried only the
  provenance. A tag with no section here is not published.

### Documented

- **The same TQ1_0 Kitten model and seed give different audio on the CPU and on CUDA, and the README now says
  why** ([#152](https://github.com/dandelion-love/ggtts/issues/152)). On the CPU, ggml multiplies a packed TQ1_0
  matrix by first rounding the activations to 8-bit integers with one scale per block of 256 values (Q8_K); the
  weights are read exactly. CUDA holds the same weights as exact f16 and keeps the activations in floating point,
  as does `--weights f32` on either device. Measured on one model, the CPU's packed logits are within cosine
  0.99983 of the float reading of the same file, which is below the ternary parity bar (0.9999); sampled token
  sequences part after a median of 15 tokens. Speech-recognition error rates on 45 lines did not differ measurably
  between the two, and nobody has compared them by ear. This is not new in this release: it has been so since
  TQ1_0 loaded on both devices (v0.1.0-rc.8).
- **Which archive to download**, and that the same seed on the Windows and Linux CPU archives is not byte-identical
  audio, are in the README.
- **How to use each binding: [docs/bindings](docs/bindings/README.md)**
  ([#192](https://github.com/dandelion-love/ggtts/issues/192)). One page each for the C library, Kotlin on Android
  and Python, and a table comparing them (for one, the C and Kotlin bindings download the default model only when
  asked, while Python downloads it unless `offline=True`). Each page shows how to get the binding and a first render
  that works, then covers loading options, streaming and stopping, every error code and what to do about it,
  threads, freeing, Kitten-TTS 2 and platform notes. Every code example is a file CI compiles and runs on the fake engine. The README's
  C library and Python sections, `docs/android/binding-api.md` and `crates/ggtts-py/README.md` now point there.
  There is still no published Android package: the Kotlin page says how to build the class and its library into an
  app.

## v0.1.0-rc.10 (2026-11-11)

The command-line tools render the same as in v0.1.0-rc.9; this release changes the C ABI and the Kotlin binding.

### Added

- **The C and Kotlin binding take a Qwen3-TTS speaker and style instruction.** The C-ABI is now version 2:
  `GGTTS_ABI_VERSION` in `ggtts.h` and `ggtts_abi_version()` in the library. `ggtts_load_with` is `ggtts_load` plus
  a `ggtts_settings` struct (`size`, `speaker`, `instruction`; start from `GGTTS_SETTINGS_INIT`), and in Kotlin
  `Ggtts.load` takes `speaker` and `instruction` as nullable named parameters. NULL or empty is no setting, and the
  output is then what `ggtts_load` gives, sample for sample. An unknown speaker (the message lists the model's
  speakers) and an instruction on a checkpoint that takes none are refused while loading with `GGTTS_ERR_ENGINE`
  (a `GgttsException` in Kotlin); either setting on another engine is `GGTTS_ERR_ARG`. The existing functions keep
  their signatures and behaviour, and the five-parameter Kotlin `Ggtts.load` stays in the compiled class, so code
  built against it runs without recompiling. Without a speaker the binding still uses `hk_cantonese_speaker`, so the
  v0.0.5 talker (`hk_voice_343`, `hk_voice_777`) needs one; resolving the default model and its default speaker in
  the binding is [#164](https://github.com/dandelion-love/ggtts/issues/164).

Pull requests: [#165](https://github.com/dandelion-love/ggtts/pull/165), promoted in
[#166](https://github.com/dandelion-love/ggtts/pull/166).

## v0.1.0-rc.9 (2026-11-11)

Superseded by v0.1.0-rc.10, which renders the same from the command line.

### Fixed

- **The Linux CPU archive starts on Ubuntu 22.04 again.** The archives of v0.1.0-rc.7 and rc.8 were built on Ubuntu
  24.04 and needed glibc 2.39 (`GLIBC_2.38`/`GLIBC_2.39` not found on older systems,
  [#85](https://github.com/dandelion-love/ggtts/issues/85)). The archive is now built on Ubuntu 22.04, and the
  release refuses a Linux CPU binary that needs more than Ubuntu 22.04 ships: glibc 2.35, libstdc++ `GLIBCXX_3.4.30`
  and `CXXABI_1.3.13`, libgcc_s `GCC_12.0.0`, libgomp `GOMP_5.1`/`OMP_5.1` (`scripts/check_glibc_floor.py`). The
  CUDA archive was already built on Ubuntu 22.04 and is unchanged.

### Added

- **`ggtts-render --instruction TEXT`** passes a natural-language style instruction ("Speak slowly and softly.") to a
  Qwen3-TTS checkpoint that takes one: `custom_voice` at 1.7B, or `voice_design`. It is placed before the prompt as
  the reference runtime places it, and the tokens match the reference's on CPU. A `base` checkpoint, a 0.6B
  `custom_voice` checkpoint and the other engines refuse it with an error naming the checkpoint type; an empty
  instruction is no instruction, and renders exactly as before. In the library it is
  `ChunkRequest::instruction` and `RenderOptions::instruction`. A story trace's `chunk_begin` records it as
  `instruction` when there is one; a strict `ggtts-trace/2` reader built against the older schema must allow that
  field. Code that builds a `ChunkRequest` must now set `instruction` (`None` for none). In this release the C and
  Kotlin binding does not carry an instruction; v0.1.0-rc.10 adds it.
- **A render with no model downloads the default one.** `ggtts-render --text "..." --out x.flac` with no `--model`
  renders with Qwen3-TTS on the talker and codec of `jmtl/hk-cantonese-cc0-qwen3-tts-GGUF` v0.0.5 (2.33 GB, pinned
  by commit and sha256) and the speaker `hk_voice_343`. The first run says what it will download, from where, how
  large and where to (at every log level), reports progress every 5 s, then downloads over HTTPS only into a
  per-user cache and verifies each file before use; later runs download nothing. A download that receives nothing
  for 60 s fails. `GGTTS_CACHE_DIR` moves the cache. `--offline` never downloads, and names any missing file and its URL.
  A path given with `--model` or `--codec` is used as it is, never downloaded over or held to a pinned hash, and may
  be mixed with a default file. Until now a render without `--model` was an error. See "Default model files" in
  the README.
- **Every report records the model files** under a new `models` list: role, path, sha256, whether the file came
  from the cache or a given path, and a cached file's URL. It is in the timing report, the duration report, the
  instrument `report.json` (a render's, not `ggtts-measure`'s) and `run.log`, and the trace header, which now also
  fills `model_sha256` and `codec_sha256`. Every render prints the same at the default log level. A given file is
  hashed once per run. The formats keep their versions (`ggtts-timing/1`, `ggtts-duration/1`, `ggtts-report/2`,
  `ggtts-trace/2`); a document without `models` is still valid.
- **ggtts-render links an HTTPS client** (ureq with rustls and its bundled Mozilla roots; no OpenSSL or other
  system TLS library). `licenses/rust-crates.txt` lists the crates it adds.
- **The Kitten tools ship in every archive.** `ggtts-kitten-convert` (the language model and decoder GGUFs from the
  published model) and `ggtts-kitten` (`prepare`, a reference voice from a clip) sit beside `ggtts-render`, so a
  Kitten render needs only an archive and the upstream model files, and no Python. A Kitten GGUF converted before
  the tokenizer was embedded is refused with the command that converts it again; every refusal on that path names
  the file it expected and the shipped command that makes it. The archive carries the Kitten guide as
  `README-kitten.md`, with the model's pass-through terms, and the licences of the sources the engine ports.
  In the CUDA archive the Kitten tools are CPU builds: they need no GPU, and a CUDA-linked `ggtts-kitten` would
  have carried a second copy of the CUDA kernels.
- **Every binary's `--version` prints the ggtts commit** it was built from, between the tag and the ggml pin; the
  release refuses an archive whose binaries disagree with `BUILDINFO.json`'s `ggtts_commit`.

Pull requests: [#156](https://github.com/dandelion-love/ggtts/pull/156),
[#157](https://github.com/dandelion-love/ggtts/pull/157), [#159](https://github.com/dandelion-love/ggtts/pull/159),
[#162](https://github.com/dandelion-love/ggtts/pull/162), promoted in
[#163](https://github.com/dandelion-love/ggtts/pull/163).

## v0.1.0-rc.8 (2026-11-11)

Superseded by v0.1.0-rc.9: this release's Linux CPU archive does not start on Ubuntu 22.04 (glibc 2.35), and its
archives cannot render Kitten-TTS 2 models without building the Kitten tools from source.

### Read this before upgrading from v0.1.0-rc.7

- **A story can render differently at the same seed.** The story splitter used to drop short fragments and some
  punctuation; it now keeps every non-whitespace character of the input, in order. A story whose chunks change gets
  different audio from rc.7 at the same seed; a story whose chunks are unchanged keeps its chunks and seeds.
- **Invalid input is refused before anything is rendered.** A request with nothing to say (for example only
  punctuation) is now an error, reported before the model is loaded or an output file is created.
- **Traces are `ggtts-trace/2`.** `ggtts-render --trace` writes `ggtts-trace/2`; this release still reads
  `ggtts-trace/1`. A reader that accepts only `/1` must be updated. The header now records the trace level
  (`--trace-level 1|2`) and what `p_stop` means.
- **Reports are `ggtts-report/2`.** Instrument envelopes and the merged report are written as `ggtts-report/2`
  (`schemas/ggtts-report-2.schema.json`). `ggtts-report/1` envelopes are still read and are normalized to `/2`; a
  reader that accepts only `/1` cannot read the new reports.
- **`p_stop` means something else for Qwen3-TTS.** It is now the end-of-speech share of the weights the sampler
  actually draws from (after temperature, top-k and top-p), labelled `qwen-sampler-weights/1` in the trace header
  and in each stop-hook record. Values from rc.7 traces and reports are not comparable with new ones; an old,
  unlabelled trace still reads, with its `p_stop` meaning reported as `unknown`. Strict readers of the stop-hook
  JSONL must allow the new `p_stop_semantics` field.
- **The x86-64 CPU archives need AVX2, FMA, F16C and BMI2**, and an operating system that enables AVX state. They
  do not need AVX-512, and they no longer depend on the instruction set of the machine that built them.

### Added

- **`ggtts-render --speaker NAME`** selects a named speaker of a Qwen3-TTS model, for example
  `--speaker hk_voice_343` or `--speaker hk_voice_777` with `jmtl/hk-cantonese-cc0-qwen3-tts-GGUF` v0.0.5. Without
  it the default is still `hk_cantonese_speaker`. A name the model does not have is an error that lists the
  model's speaker names. The option is refused for other engines.
- **`ggtts-measure --audio-state raw|trimmed|unknown`** records what you know about the audio you hand it; the
  default is `unknown`. Reports no longer claim `trimmed` for audio whose state was never stated.
- **Timing in traces and a `render-timing` instrument**: the time to first audio, the render's real-time factor and
  per-stage totals, from a streaming story trace. `ggtts-render --timing-report FILE` writes a `ggtts-timing/1` report
  (`docs/timing-and-logging.md`).
- **A `pitch-range` instrument**: the median and range of voiced pitch. **It needs Node.js** on the machine that
  runs it; its detector (Pitchy and fft.js) is bundled in the archive, so it needs no npm install and no network.
  Without Node.js the instrument is skipped, and a run that requires it is incomplete.
- **A `loudness-ends` instrument**: the loud and soft ends of the speech level. It needs the Python environment in
  its README (NumPy, SciPy, librosa, soundfile).
- **Two optional speech-recognition instruments, `asr-sensevoice` and `asr-qwen`**: character error rate of a
  render against a reference text, with a model you supply. They run on the CPU by default under `ggtts-measure`,
  and on CUDA when asked (`--instrument-device`).
- **Kitten-TTS 2 models in the experimental `TQ1_0` layout load on the CPU and on CUDA** (`docs/tq1-cpu.md`). On
  CUDA each matrix is expanded at load to f16, checked value for value. The CPU's packed path and CUDA are different
  numeric paths, so the same model and seed do not give the same tokens on the two
  ([#152](https://github.com/dandelion-love/ggtts/issues/152)). This changelog as published with rc.8 said they
  were refused on CUDA; the rc.8 code already loaded them there.
- **Licence notices in every archive**: `THIRD_PARTY.md`; `licenses/ggml-LICENSE.txt` for the statically linked
  ggml; `licenses/rust-crates.txt`, generated from the dependency tree, with the licence texts of every Rust crate
  linked into the two binaries; and the licence file beside each bundled third-party source (Pitchy, fft.js, the
  speech-core selection). The CUDA and cuBLAS libraries are not bundled and are not covered.

Pull requests: [#86](https://github.com/dandelion-love/ggtts/pull/86),
[#90](https://github.com/dandelion-love/ggtts/pull/90), [#92](https://github.com/dandelion-love/ggtts/pull/92),
[#93](https://github.com/dandelion-love/ggtts/pull/93), [#95](https://github.com/dandelion-love/ggtts/pull/95),
[#96](https://github.com/dandelion-love/ggtts/pull/96), [#97](https://github.com/dandelion-love/ggtts/pull/97),
[#98](https://github.com/dandelion-love/ggtts/pull/98), [#99](https://github.com/dandelion-love/ggtts/pull/99),
[#100](https://github.com/dandelion-love/ggtts/pull/100), [#103](https://github.com/dandelion-love/ggtts/pull/103),
[#114](https://github.com/dandelion-love/ggtts/pull/114), [#115](https://github.com/dandelion-love/ggtts/pull/115),
[#117](https://github.com/dandelion-love/ggtts/pull/117), [#122](https://github.com/dandelion-love/ggtts/pull/122),
[#123](https://github.com/dandelion-love/ggtts/pull/123), [#125](https://github.com/dandelion-love/ggtts/pull/125),
[#126](https://github.com/dandelion-love/ggtts/pull/126), [#128](https://github.com/dandelion-love/ggtts/pull/128),
[#129](https://github.com/dandelion-love/ggtts/pull/129), [#133](https://github.com/dandelion-love/ggtts/pull/133),
[#134](https://github.com/dandelion-love/ggtts/pull/134), [#135](https://github.com/dandelion-love/ggtts/pull/135),
[#136](https://github.com/dandelion-love/ggtts/pull/136), [#138](https://github.com/dandelion-love/ggtts/pull/138),
[#141](https://github.com/dandelion-love/ggtts/pull/141), [#142](https://github.com/dandelion-love/ggtts/pull/142),
[#144](https://github.com/dandelion-love/ggtts/pull/144), [#146](https://github.com/dandelion-love/ggtts/pull/146),
[#148](https://github.com/dandelion-love/ggtts/pull/148), [#149](https://github.com/dandelion-love/ggtts/pull/149),
and [#151](https://github.com/dandelion-love/ggtts/pull/151), promoted in
[#131](https://github.com/dandelion-love/ggtts/pull/131). #102, #105, #109 and #116 were merged into feature branches
and reached rc through the pull requests above.

## v0.1.0-rc.7

Released before this changelog existed; the tree at the tag has no CHANGELOG.md. It reached `main` through
[#84](https://github.com/dandelion-love/ggtts/pull/84). Its release page is no longer published; the tag
`v0.1.0-rc.7` remains.
