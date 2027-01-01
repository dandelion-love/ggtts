# Cantonese delivery controls · v1

This is an offline, text-only sanity check. All 32 Cantonese cases were
written for this repository under its MIT licence. Labels are provisional
editorial judgments about delivery. They haven't been validated by listeners.
The synthetic cases and controls were designed together. A good result on
these cases alone cannot justify a reader default.

## Run the check

From `android/fold8`, set `JSON_JAR` to the path of a host org.json jar.
Use a JDK with Java 8 compatibility.

```sh
out=$(mktemp -d)
javac -encoding UTF-8 -cp "$JSON_JAR" -d "$out" \
  src/dev/ggtts/fold8/Fixtures.java test/FixturesTest.java
java -cp "$out:$JSON_JAR" dev.ggtts.fold8.FixturesTest
```

## Inputs and outcomes

- `assets/cantonese-v1.json` uses eight tuning cases (A) and 24 held-out
  cases (B). Passage IDs group related rows and cannot span splits. Keep
  all future threshold selection on A. Neither current control has a
  confidence threshold. Record model, prompt, thresholds and runtime
  settings before running B. The four smoke cases are drawn from B, so
  never use smoke results to tune a candidate or add them to the full count.
- Each case's SHA-256 covers UTF-8 fields joined with LF, without a final
  LF, in this order — ID, passage, split, context, target, acceptable
  speakers, acceptable emotions. Join labels within a field with one ASCII
  space. A revision to the benchmark should receive a new version and pins.
- Supply only `Case.prompt()` to a model. It returns the exact preceding
  context, intact target clause and complete speaker vocabulary. The ID,
  key and split stay outside the inference request. Both controls use the
  same small attribution rule. Unattributed quotations have no predicted
  speaker. Narration is distinct from any character.
- The neutral control never changes emotion. The rule control uses only
  an explicit named speaker and cue directly introducing a quoted clause.
  Compare B02 with B06 for scope and B14 for a negated cue. B01 and B05
  have identical target words in different contexts.
- A missing confidence differs from zero. Predicted intensity, pace, volume
  and description are separate optional fields. Never export the local
  serialized decision with its speaker name or generated prose.
- For real-time speech timing use the independent 24-read `live-read-1`
  profile. These 24 interpretation cases are different inputs.

## Score interpretation

The confusion matrix uses gold rows and prediction columns, including an
abstain column. Twenty B cases each carry one emotion label, five per class.
Compute F1 per emotion as twice the diagonal count divided by the sum of
its row and column totals. An abstention adds to the row total. Average
defined F1 values and record unavailable ratios as JSON null. Four B cases
accept multiple emotions and contribute to separate set agreement. Coverage
is the fraction of all answers with a non-abstaining emotion. Speaker
accuracy accepts any listed speaker over all rows. False intervention is
a non-neutral, non-abstaining emotion on a uniquely neutral target.

For description requests, pass one raw value per request (null for missing)
to `scoreDescriptions`. Format requires a nonempty string. Compliance adds
the 80-code-point bound and excludes control, format, line separator and
markup characters. These checks make no semantic or safety determination.

On the full v1 list the neutral macro F1 is 0.1 and the cue control scores
0.71875. Both get 20 of 24 speakers and all four ambiguous sets. The
four-case smoke test contains easy explicit cues and is only a wiring
check. Report partial runs separately.
