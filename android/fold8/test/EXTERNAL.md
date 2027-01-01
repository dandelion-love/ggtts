# Independent Chinese host evaluation

Issues #1529 and #1530 test interpretation on text only. There is no TTS, device timing, voice identity inference from audio or Cantonese listening claim. This is a local exploratory screen. No source material is included in the APK, repository or result file.

## Inputs

Obtain authorized local copies of the following files in an otherwise empty directory. Keep this directory outside the checkout. The runner checks the three file hashes and the model hash. See the dataset authors' terms before using their material.

- [CPED test_split.csv](https://github.com/scutcyr/CPED/blob/1e4b81c28a123f22387e06664f37e5dc9322380f/data/CPED/test_split.csv)
- [Chinese novel test_unsplit.txt](https://github.com/YueChenkkk/Chinese-Dataset-Speaker-Identification/blob/dfb9513ae0347d2983781e87a8e4124e3f2522ec/dataset/test/test_unsplit.txt) and [name_list.txt](https://github.com/YueChenkkk/Chinese-Dataset-Speaker-Identification/blob/dfb9513ae0347d2983781e87a8e4124e3f2522ec/dataset/name_list.txt)
- d1-omni-600M-Q8_0.gguf from the Fold Lab model catalog in MODEL_DIR

Use Python 3.11+ and the pinned llama.cpp revision in native/build.sh. Set LLAMA_DIR and JNI_INCLUDE as in the Fold Lab README. Run from android/fold8 with EVAL_DIR and MODEL_DIR set to absolute paths. The following CPU flags require AVX512 VNNI and VBMI. Omit unsupported flags on other CPUs. Different kernels may affect close choices.

```sh
cmake -S native -B build/host -G Ninja -DCMAKE_BUILD_TYPE=Release \
  -DGGML_LLAMAFILE=ON -DGGML_AVX512=ON -DGGML_AVX512_VNNI=ON -DGGML_AVX512_VBMI=ON
cmake --build build/host --target eval_choice -j 3
test/run-external.sh
```

Three CPED workers and one novel worker run concurrently, one inference thread each. Each worker checkpoints after every decision. Reuse EVAL_DIR only to resume an identical run with the same binary. A new experiment must use a fresh directory. Recompute report.json from the completed checkpoints with `python3 test/score_external.py "$EVAL_DIR" "$EVAL_DIR/report.json"`. Predictions are indices. Only argmax is used. The original engine's shared temperature is positive and does not change the winner. The experiment makes no calibration claims.

## Protocol

The model sees a task question, candidate options, target and zero, two or four previous lines in source order. No future lines, answer keys, metadata or earlier decisions are included. Context two is the primary model comparison. The other windows are ablations. The hybrid uses a cue rule if matched and otherwise reuses the two-line prediction. Hybrid call counts are simulated. The controls are exploratory and were written after inspecting the source schema and a few pilot rows. No model training or test-based parameter sweep is performed.

### CPED

Group the 27,438 test rows in file order by dialogue ID. Retain groups with at least five turns, shuffle with Python random seed 1524 and choose one uniform eligible target per group starting with its fifth turn. Score emotion on 500 targets and location and dialogue act on the same first 300. These 1,100 task cases share 500 targets. Keep the original English label strings in lexical order, including all available choices even if a class has zero sampled references. Report accuracy and unweighted mean F1 over reference classes present in each sample.

Scene means location. Default controls always predict neutral, home and statement-non-opinion respectively. Rules use simple Chinese lexical patterns on the target for emotion and act, and up to four preceding lines plus the target for location. No speaker names from metadata are included. Settings may be invisible in dialogue alone. This sample favors longer conversations and is not the complete official test set.

### Novel attribution

Use all 298 test instances and their central quotation. Search the ten preceding sentences for known aliases, rank characters by most recent literal match and break ties by descending alias-list index. Present up to five canonical names in that order and an other-speaker choice. When none occur, supply an additional unknown choice. No reference speaker is inserted. Option order conveys recency even for the quote-only condition. This is a forward-only constrained task, not a replication of the original protocol with future context.

The naive rule selects the most recently mentioned name. The hybrid keeps that choice after a speech verb at the end of the previous sentence and otherwise defers to d1. Reference index -2 means the correct name was unavailable. An other-speaker answer cannot identify the character and counts as a miss. Report category and candidate-conditional results separately. Character indices are local to each question. Never compute speaker macro F1 from those indices.

All three arms must be present and valid for a complete report. Compare model corrections against regressions on the exact same cases. Favor reevaluation on separate titles or shows before generalizing.

## Frozen d1-600M baseline

[Aggregate results](host-baseline.json) cover 4,194 verified predictions. The source revision identifies the evaluator. Only the summary is committed. Keep official test examples out of training and model selection.

| Correct predictions | Rules | Target | Two lines | Four lines | Hybrid |
|---|---:|---:|---:|---:|---:|
| Emotion / 500 | 151 | 119 | 85 | 102 | 88 |
| Location / 300 | 158 | 63 | 105 | 104 | 99 |
| Dialogue act / 300 | 171 | 36 | 39 | 26 | 64 |
| Speaker / 298 | 164 | 32 | 110 | 125 | 131 |

Four preceding turns raised location macro F1 to 0.202 versus 0.134 for the rule control. Accuracy fell. Speaker identification was limited by the 267 retrievable references. Compare any future model on the same rows with the same candidate ordering, and report new retrieval strategies separately.
