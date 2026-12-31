# Share a benchmark

`ggtts-render --benchmark` measures how fast your computer makes speech. You can then share the result, which helps us
choose better defaults for hardware we don't have. It works on Linux, Windows and macOS.

## Run it

1. [Install the command line tools](journeys/terminal.md).
2. Plug in the charger and close other apps, so that nothing else slows the run.
3. Run this:

   ```sh
   ggtts-render --benchmark
   ```

The first run downloads the default model, about 1.59 GB, unless you already have it. The benchmark then makes speech
from eight Cantonese texts of 15 to 240 characters, after a warm-up that isn't counted. This usually takes 2 to 20
minutes, depending on the processor. It shows the time left once the warm-up is done, and it doesn't play or keep the audio.

These options are the only ones it takes:

| Option | Use |
|---|---|
| `--device cuda` | Measure an NVIDIA GPU with the CUDA build |
| `--threads N` | Set the number of CPU threads |
| `--model NAME` | Measure another [released model](model-downloads.md) (`ggtts-render --models` lists the names) |
| `--codec FILE`, `--engine NAME`, `--profile NAME` | As for a [normal render](options.md) |
| `--offline` | Don't download anything |

Put `--benchmark` first. To keep the report in a file, add `> report.json`.

## Read the result

**RTF** is the time to make the speech divided by the length of the speech. An RTF of 0.5 means that ten seconds of
speech take five seconds to make. Under 1 is faster than real time. The time to load the model is not included.

Run it twice if you can. If the two results differ by more than a few percent, something else was using the computer.

## What the report holds

| Part | Contents |
|---|---|
| Computer | Operating system and version, processor name, number of cores, memory, and the GPU's name with `--device cuda` |
| ggtts | Version, source commit and ggml commit |
| Run | Model name and file checksums, device, threads, profile and scheduler |
| Results | For each text: its id, length, seconds of audio, seconds to make it, RTF and time to the first audio |

It holds no user name, computer name, serial number, file path, text or audio. The
[schema](../schemas/ggtts-benchmark-1.schema.json) lists every field and allows no others.

## Share it

**The command sends nothing.** It prints the whole report and then a link. The link opens a GitHub form with the report
filled in. Nothing is posted until you read it and press **Create**, and you need a GitHub account.

The issue is public and shows your GitHub name. If the computer belongs to your employer, check that you may run
ggtts on it and share its details.

## How shared results are used

Maintainers check each report before using it:

```sh
gh api repos/dandelion-love/ggtts/issues/N --jq .body | python3 scripts/check_benchmark_report.py -
```

The check refuses a report with the wrong fields, implausible numbers or numbers that don't agree with each other. It
treats the issue as data and never runs any of it. A report that passes could still be wrong or made up. So:

- a shared result is always labelled "reported by a user" and kept apart from our own [measurements](../benchmarks/releases/README.md);
- it can show us where to look, but it never sets a default or passes a release check on its own.

Please don't attach audio. Listening tests are run separately, by invitation.
