# Model downloads and cache

## Default model files: what ggtts downloads, and when

With no `--model`, `ggtts-render` renders with the Qwen3-TTS engine on its default files, so text is all a render
needs:

```bash
ggtts-render --text "我哋聽日一齊去海邊睇日落。" --out x.flac
```

The first such run downloads the two files below (1.59 GB in all) into a per-user cache, checks each against its
pinned sha256, and renders; later runs download nothing. Before it starts, the run says what it will download, from
where, how large, and where it will be stored, and it reports progress every 5 seconds. These lines print at every
`--log-level`, so a download is never silent. The default speaker is `hk_voice_343`; the model's other speaker is
`hk_voice_777`.

| Role | File | Size | sha256 | Licence |
|---|---|---|---|---|
| talker | `qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf` | 1,298,869,504 bytes | `132d0566167ce5b2a9ac8244e41d86417010f2b078645e8b9499a25abbd6b011` | Apache-2.0 |
| codec | `qwen-tokenizer-12hz-q8_0.gguf` | 291,150,624 bytes | `7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824` | Apache-2.0 |

On Android builds with LiteRT, the default codec also has an optional GPU decoder: `qwen-codec-12hz-litert-b16-fp16-gpufix1.tflite` (228,517,136 bytes, SHA-256 `93c15b08ce9d5e2ceb4e758bf99415c5e79a5742160cd95b3dcb873df5e82fd4`), pinned at model-repository commit `46aace71d818069217c76d1dd5232554013fc53d`. It carries context across 16-frame blocks. It is downloaded and checked separately; if unavailable the app can use the ggml codec. Explicit decoder files still take precedence.

Both come from [jmtl/hk-cantonese-cc0-qwen3-tts-GGUF](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF)
fetched by an exact commit so the files cannot change under a pinned hash: the talker at
`17283d54d7b3f454f1f61c77d3d5c2a5ea966a08` and the codec, which is the same file in every 1.7B release, at
`3fc8293176c9208354759510817cfccc161dabbb`. The talker is the v0.0.6 release's 4-bit talker: the q8_0 talker with its
transformer blocks' linear weights requantized to Q4_0 (`crates/ggtts-qwen3-tts/scripts/cp_requant.py`), heads,
embeddings and norms as released. The same requantized talker of v0.0.5 generates about 1.45x faster on a desktop CPU
than its q8_0 talker and was judged not worse in a blind listen. The q8_0 talker stays available as the named model
`hk-cantonese-1.7b-q8`. "Latest" means the newest release this build of ggtts knows about; a newer release
arrives with a new ggtts. The table is `ggtts_models::QWEN3_TTS` in `crates/ggtts-models`.

**Licences of the files ggtts can fetch.** The repository's card gives the licence of the weights as "Apache-2.0,
matching Qwen3-TTS 12Hz 1.7B, which these weights derive from", and describes the codec as an unmodified conversion
of `Qwen/Qwen3-TTS-Tokenizer-12Hz` (Apache-2.0). The card also says the voice is one pseudonymous Common Voice
contributor's, dedicated under CC-0, and sets out responsible-use terms (the voice is a real person's: no
impersonation, and label synthetic audio); read the card before using the voice. These licences are the models',
not this repository's.

## Moving from v0.0.5 to v0.0.6

The default model, `hk-cantonese-1.7b`, is now v0.0.6, and `hk-cantonese-1.7b-q8` is its 8-bit talker. v0.0.6 also reads
Mandarin: ask for it with `--language cmn`, or with `--read-language cmn` for one read. Nothing else in it changed, so
its Cantonese and its speed are the same as before. The
[model card](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF) says how its languages were checked.

**What is downloaded.** Only the new talker: 1.30 GB, or 2.04 GB for the 8-bit one. The codec and its LiteRT export are
the same files, so ggtts uses the copies it has. `ggtts-render` and Python download the talker the next time you use the
default model or its name. The C and Kotlin bindings download it only when your program allows downloads.

**To stay on v0.0.5**, name it. Its files are used from the cache as they are.

```bash
ggtts-render --model hk-cantonese-1.7b-v0.0.5 --text "我哋聽日一齊去海邊睇日落。" --out x.flac
```

The 8-bit talker of v0.0.5 is `hk-cantonese-1.7b-v0.0.5-q8`. In an options document and in the bindings, give the same
name as `load.model`, or as the model argument.

**Without a network**, `hk-cantonese-1.7b` is refused when only v0.0.5 is in the cache. The message names
`hk-cantonese-1.7b-v0.0.5`, which you can load at once.

**In the reader app** nothing changes until you ask for it. After an update of the app, the reader goes on with the
v0.0.5 files on your device, also without a network. **Settings** then shows one line with the size of the download,
"v0.0.6 adds Mandarin. 1.30 GB.", and an **Update** button. Until you press it, the app downloads
nothing. If the download stops or fails, the reader goes on with v0.0.5. After the update you can choose
v0.0.5 again under **Version and size** on the model's card. If you choose the 1.7B card while another model is in use,
you get v0.0.6, and the app asks before it downloads. If you gave your own codec or prepared voice file in **Settings**, the reader
keeps using it, before and after the update. A new installation gets v0.0.6. An unfinished audiobook goes on with the
version it was started with, and saved reads still play.

**The old file stays.** ggtts does not delete v0.0.5's talker. To free its 1.30 GB, delete the folder
`models/90ab4088135cd5337aaffee4addcde5437b33bcdc3d542cda225d4908c4b762f` in the cache. "Where the cache is", below, says
where to find it. In the reader app on Android, the file is in the folder you chose for the models, with `v0.0.5` in its
name.

A steering vector made for v0.0.5 works on v0.0.6 in the same way, because the layers it acts on are the same.

## File roles: what each engine is loaded from

Each engine names the files it is loaded from by role, in its row of the engine registry
(`crates/ggtts-core/src/engines.rs`). The loader, `ggtts-render`, the bindings and the options schema
(`x-ggtts-engines.files`) read that row. A released model's files carry the same role names, so a release and a path
resolve the same way.

| Engine | Role | Given by | Required | What it is |
|---|---|---|---|---|
| `qwen3-tts` | `talker` | `load.model` (`--model`) | yes | the talker GGUF |
| | `codec` | `load.codec` (`--codec`) | yes | the codec GGUF |
| | `voice` | `load.voice` (`--voice`) | no | a reference voice to clone |
| | `codec_litert` | `load.codec_litert` (`--codec-litert`) | no | the codec decoder exported to LiteRT |
| `kitten-tts-2` | `model` | `load.model` | yes | the LM GGUF |
| | `codec` | `load.codec` | yes | the S3Gen GGUF |
| | `voice` | `load.voice` | yes | a prepared reference voice JSON |
| `voxcpm` | `model` | `load.model` | yes | the VoxCPM GGUF, which holds the language models, the flow head and the VAE |
| | `vae` | `load.codec` | no | a VoxCPM GGUF of the same version, whose audio decoder is used in place of the model file's |
| | `voice` | `load.voice` | no | a clip of a voice to clone (WAV or FLAC), or a record naming a clip and its transcript |
| | `codec_litert` | `load.codec_litert` (`--codec-litert`) | no | VoxCPM2's audio decoder exported to LiteRT (`scripts/litert/voxcpm_vae_export.py`) |
| | `flow_litert` | `load.file` (`--file flow_litert=PATH`) | no | VoxCPM2's flow head exported to LiteRT (`scripts/litert/voxcpm_flow_export.py`) |

`load.model`, `load.codec` and `load.voice` are the same three options on every engine: they give the engine's first
three roles, in the registry's order. The C library's load calls take the same three files by position, so an engine
with other role names loads through them unchanged. A role beyond those, with no option of its own, is given by key:
`load.file` (`--file ROLE=PATH`, repeatable).

```bash
ggtts-render --engine fake-latent --model lm.gguf --codec vae.gguf --file vae_encoder=enc.gguf --text 你好 --out o.flac
```

That is the latent test engine, which reads no file and names the roles of an engine of latents (`model`, `vae`,
`vae_encoder`), so loading by role can be tried without a model. The render's reports list each file under its role.

Two refusals come before anything is opened, each naming the role and the engine's roles:

* a required role that is not given: `the kitten-tts-2 engine needs its voice file (--voice), ...; its files are:
  model, codec, voice`
* a role the engine does not have: `load.file: the fake-latent engine has no file role "talker"; its files are: model
  (optional), vae (optional), vae_encoder (optional)`

A file given by one of the three options to an engine that has no role for it (a `--voice` on the latent test
engine) is listed in the reports under the option's name and not read, as before.

Device profiles (`load.profile`) are held per engine in the same way: each profile names the engine it was measured
with, and an engine with none runs on its own defaults ([options.md](options.md)).

## Named models: choosing a released model by name

`--model` (`load.model` in an options document and every binding) also takes the name of a released model. ggtts
then downloads its files into the same cache, checks them against their pinned sha256, and renders, exactly as for
the default. `--offline` refuses to download, and the report records each file as it does for the default.

```bash
ggtts-render --models
ggtts-render --model hk-cantonese-1.7b --text "我哋聽日一齊去海邊睇日落。" --out x.flac
```

| Name | Engine | Files | Size | Licence | Default |
|---|---|---|---|---|---|
| `hk-cantonese-1.7b` | qwen3-tts | the talker and codec in the table above (v0.0.6, 4-bit talker, on Qwen3-TTS 12Hz 1.7B) | 1.59 GB | Apache-2.0 | yes |
| `hk-cantonese-1.7b-q8` | qwen3-tts | the v0.0.6 8-bit talker (`qwen-talker-hk-cantonese-cc0-v0.0.6-q8_0.gguf`, 2,042,834,176 bytes, sha256 `4f79ab9a…777f8407`, at commit `17283d54…`) and the same codec | 2.33 GB | Apache-2.0 | no |
| `hk-cantonese-1.7b-v0.0.5` | qwen3-tts | the v0.0.5 4-bit talker (`qwen-talker-hk-cantonese-cc0-v0.0.5-q4_0.gguf`, 1,298,869,472 bytes, sha256 `90ab4088…8c4b762f`, at commit `3fc82931…`) and the same codec: [the default before v0.0.6](#moving-from-v005-to-v006) | 1.59 GB | Apache-2.0 | no |
| `hk-cantonese-1.7b-v0.0.5-q8` | qwen3-tts | the v0.0.5 8-bit talker (`qwen-talker-hk-cantonese-cc0-v0.0.5-q8_0.gguf`, 2,042,834,144 bytes, sha256 `4eb27e5a…f9227041`, at commit `e6a82329…`) and the same codec | 2.33 GB | Apache-2.0 | no |
| `hk-cantonese-0.6b` | qwen3-tts | the 0.6B v0.0.1 talker and the same codec | 1.26 GB | Apache-2.0 | no |
| `hk-cantonese-kitten-tq1` | kitten-tts-2 | [Cantonese LM and S3Gen decoder](../crates/ggtts-kitten/README.md), plus a separately prepared voice JSON | 2.34 GB before voice | Stellon Labs Community License (LM), MIT (decoder) | no |
| `voxcpm2-2b-q4k` | voxcpm | VoxCPM2 (2B), 4-bit, one file: `voxcpm2-q4_k.gguf` of [`bluryar/VoxCPM-GGUF`](https://huggingface.co/bluryar/VoxCPM-GGUF) at commit `7a16c13b…`, sha256 `2cadf3a2…6eb4f15b` | 1.52 GB | Apache-2.0 | yes, for `--engine voxcpm` |
| `voxcpm-1.5-0.8b-q4k` | voxcpm | VoxCPM 1.5 (0.8B), 4-bit, one file: `voxcpm1.5-q4_k.gguf` of the same repository and commit, sha256 `d3004553…a1804397` | 0.61 GB | Apache-2.0 | no |

The [0.6B model card](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-0.6B-GGUF) describes it as a pre-release with more reading errors than the 1.7B. Its talker is pinned at commit `bfa29a905295edf621ae914c2c8a77638bafa7b4`, 968,588,352 bytes, sha256 `e5644315b510765a7b9eb18bc92d8e45b3c9927a101a4f45f385b9aebcacbf7b`. The codec is bit-identical to the 1.7B's and is reused from the cache.

`ggtts-render --models` prints this table from the build itself, with whether each model is already cached. A name
picks its engine, so `--engine` is not needed. A name meant for a different `--engine` is refused, naming both
engines. A value that reads as a name (no path separator, no `.gguf` or `.json` ending) but is not one, and is not a
file either, is refused, listing the names this build knows. A local file whose name is a model's name is given as
`./hk-cantonese-1.7b`. A `--codec` path still wins over the named model's codec. The table is
`ggtts_models::RELEASES`, and a newer release arrives with a new ggtts, as for the default.

**A path you give always wins.** `--model` and `--codec` name files to use as they are: they are never downloaded
over and are not required to match a pinned hash, so ggtts renders unreleased models for experiments. A mix is
allowed: `--model my-talker.gguf` with no `--codec` uses your talker and the default codec. For a Qwen talker with named speakers, the model's default speaker is used unless `--speaker` selects another. An engine with no default files (Kitten-TTS 2, for now) needs
a model name from the table or its paths. Kitten-TTS 2 also needs a
[prepared voice](../crates/ggtts-kitten/README.md#convert-prepare-render), given with `--voice`.

**Where the cache is.** `$XDG_CACHE_HOME/ggtts` (else `~/.cache/ggtts`) on Linux, `~/Library/Caches/ggtts` on macOS,
and `%LOCALAPPDATA%\ggtts\cache` on Windows. `GGTTS_CACHE_DIR` overrides it. Each file is stored at
`models/<sha256>/<file name>`, so a file from another release never takes its place. Deleting the directory is
safe; the next default render downloads again.

**How a file is checked.** A download goes to a temporary name beside its final one and is hashed as it arrives.
Only when its size and sha256 match the table is it renamed into place; on a mismatch the run fails naming the file
and both hashes, and on an interruption it fails naming how much arrived. Either way the partial file is deleted.
Hashing 2 GB on every render would cost seconds, so after a file is verified a sidecar (`<file name>.verified`)
records its hash, size and modification time, and later runs trust the file while all three still match. Anything
else (a missing or edited sidecar, a changed size or time) makes the run hash the file again, and a file that no
longer matches is removed and downloaded again. The trade-off: an edit that keeps both the size and the
modification time goes unnoticed until the sidecar is deleted. Two renders starting at once each download to their
own temporary name and the rename is atomic, so a race costs a second download, never a corrupt file. Each temporary
file is locked by the process writing it (an exclusive `flock` on Linux and macOS; on Windows it is opened without
delete sharing), and a run removes a temporary file only when that lock shows its writer has exited, never by its
age. A render stopped mid-download (Ctrl-C, or killed) leaves its temporary file; the next render that needs that
file removes it at once.

**Network.** Downloads use HTTPS only: the hub's redirect to its download host is followed, but a redirect to plain
HTTP is refused. A download that receives nothing for 60 seconds fails, naming the file and how many bytes arrived,
and its temporary file is deleted.

**Offline.** `--offline` never downloads. A default file that is not already in the cache is then an error that
names the file and its URL, so it can be fetched by other means and placed in the cache, or given with
`--model`/`--codec`. If the cache holds the release that one updates, the error names that release too, because it can
be loaded now.

**What the reports record.** Every render prints one line per model file at the default log level, with its role,
path, sha256 and `cache` or `path`. Every report the render writes carries the same `models` list (role, path,
sha256, `source`, and a cached file's URL): the `--timing-report`, the `--duration-report` and the instrument
report directory's `duration.json`, the instrument report's `report.json` and `run.log`, and the `--trace` header
(which also fills its `model_sha256` and `codec_sha256`). A cached file's hash is the pinned one it was verified
against. A given file is hashed once per run, after the model loads: about 1.3 s for the 2 GB talker on one desktop
CPU. It is not cached by size and modification time, so the recorded hash is always of the bytes that were used.
