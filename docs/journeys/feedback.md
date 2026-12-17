# Offline desktop feedback

Render with `ggtts-render --out read.flac --feedback-page read.html` and your usual text and engine options. Keep the FLAC, HTML and `read.html.provenance.json` together. Verify and open the page using the desktop helper.

```sh
python3 scripts/feedback_desktop.py open read.html --audio read.flac
python3 scripts/feedback_desktop.py save read.html feedback.json --audio read.flac
```

In the offline page, play the audio in a FLAC-capable browser. Mark mispronounced CJK characters, choose a rating, and add item or page notes. The browser keeps a draft keyed to this input when local storage is available. If storage is unavailable, export the draft and later import it into the same page. Export the finished result to `feedback.json`, then run the save command to validate it and write `read.flac.feedback.json` beside the audio. If validation fails, recover the original matching artifacts and export from that page. To save again when the sidecar already exists, move or rename the earlier sidecar first.

The desktop helper checks source identity locally without an assignment server. Page fixtures check format and binding. The headless desktop walkthrough exercises playback in Chromium with a synthetic render.

[Desktop walkthrough](../desktop-feedback.md)

<!-- journey:start -->

## Journey through Offline desktop feedback

```mermaid
flowchart TD
  step_render["Render FLAC, HTML and provenance"]
  step_play["Play the verified page offline"]
  step_mark["Mark characters, rate and recover a draft"]
  step_export["Validate and save the result sidecar"]
  step_wrong["Reject the wrong audio identity"]
  step_render -->|Verify and open| step_play
  step_play -->|Play and annotate| step_mark
  step_mark -->|Export and save| step_export
  step_play -->|Audio or provenance mismatched| step_wrong
  step_export -->|Validation detects mismatch| step_wrong
  step_wrong -->|Restore matching artifacts| step_play
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Render FLAC, HTML and provenance | — | [Render FLAC, HTML and provenance](feedback.feature#L4) | [Rust](../../crates/ggtts-cli/tests/feedback_page.rs#L56) — Synthetic render compared at the decoded sample level. | — |
| Play the verified page offline | — | [Play the verified page offline](feedback.feature#L10) | [Source](../../scripts/test_feedback_desktop_walkthrough.py#L300) — Opt-in Chromium walkthrough checks an ended playback event and zero external resources for a synthetic render. | — |
| Mark characters, rate and recover a draft | — | [Mark characters, rate and recover a draft](feedback.feature#L16) | [Source](../../scripts/test_feedback_desktop_walkthrough.py#L319) — Chromium walkthrough covers draft restoration. File URL storage behavior depends on the browser. | — |
| Validate and save the result sidecar | — | [Validate and save the result sidecar](feedback.feature#L22) | [Python](../../scripts/test_feedback_desktop_independent.py#L47) — Synthetic CLI render and host save. Browser launch is mocked in this fixture. | — |
| Reject the wrong audio identity | — | [Reject the wrong audio identity](feedback.feature#L28) | [Python](../../scripts/test_feedback_desktop_independent.py#L64) — Host verification fixture alters the audio bytes and companion separately. | — |

[Journey source](feedback.json) · [How to update](README.md)

<!-- journey:end -->
