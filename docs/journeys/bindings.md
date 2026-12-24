# Integrate ggtts in your code

Choose the library build for your target, then start with its first-render example.

| Client | Package | First render | Streaming |
| --- | --- | --- | --- |
| C | Native release archive with `ggtts.h` | [first_render.c](../bindings/examples/c/first_render.c) | [stream.c](../bindings/examples/c/stream.c) |
| Python | Wheel for your platform or a maturin build | [first_render.py](../bindings/examples/python/first_render.py) | [stream.py](../bindings/examples/python/stream.py) |
| Kotlin | Android arm64-v8a AAR or host JNI build for JVM tests | [FirstRender.kt](../bindings/examples/kotlin/FirstRender.kt) | [Stream.kt](../bindings/examples/kotlin/Stream.kt) |

Use the [binding guides](../bindings/README.md) for signatures and settings. See the [release inventory](../../README.md) and [Android packaging instructions](../../android/README.md) for the AAR. An archive or package check establishes packaging only. The linked Kotlin contract runs on a host JVM with JNI.

Load once and reuse the engine for successive renders. Supply explicit files or choose a named Qwen release. The default Qwen model uses the per-user cache. C and Kotlin require opting in to download. Python downloads by default and accepts `offline=True`. For Kitten, supply the LM GGUF, S3Gen GGUF and prepared voice JSON. [Convert the models and prepare the voice](../../crates/ggtts-kitten/README.md#convert-prepare-render)

Start with a full render to confirm sample rate and output. C and Kotlin return PCM. Python can also write the result as FLAC. Handle one active render per engine. For invalid settings, inspect the C return code and `ggtts_last_error()` on the calling thread, Python's `GgttsError`, or Kotlin's `GgttsException`. Fix the option before retrying.

C callbacks stop by returning nonzero and receive `GGTTS_ERR_STOPPED` from the render call. Python callbacks and Kotlin listeners return false to stop and the render call returns false. Python also supports breaking out of its stream iterator. Reuse the loaded engine for another call after the stream ends. In C free result buffers with `ggtts_pcm_free` and release the handle with `ggtts_free`. Use a Python context manager or Kotlin `use` to close the engine when finished. [Binding comparison and error codes](../bindings/README.md#the-bindings-compared)

<!-- journey:start -->

## Journey through Integrate ggtts in your code

```mermaid
flowchart TD
  step_package["Choose a package"]
  step_model["Choose engine and model inputs"]
  step_c["Render and reuse a C handle"]
  step_py["Render with Python"]
  step_kt["Render with Kotlin"]
  step_cb["Stop a C stream"]
  step_pb["Stop a Python stream"]
  step_kb["Stop a Kotlin stream"]
  step_ci["Fix invalid C options"]
  step_pi["Fix invalid Python options"]
  step_ki["Fix invalid Kotlin options"]
  step_cf["Free the C handle"]
  step_pf["Close the Python engine"]
  step_kf["Close the Kotlin instance"]
  step_package -->|Install or build binding| step_model
  step_model -->|Load C| step_c
  step_c -->|Stream and stop| step_cb
  step_cb -->|Render again| step_c
  step_model -->|C refuses| step_ci
  step_ci -->|Correct and retry| step_model
  step_c -->|Release| step_cf
  step_model -->|Load Python| step_py
  step_py -->|Stream and stop| step_pb
  step_pb -->|Render again| step_py
  step_model -->|Python refuses| step_pi
  step_pi -->|Correct and retry| step_model
  step_py -->|Release| step_pf
  step_model -->|Load Kotlin| step_kt
  step_kt -->|Stream and stop| step_kb
  step_kb -->|Render again| step_kt
  step_model -->|Kotlin refuses| step_ki
  step_ki -->|Correct and retry| step_model
  step_kt -->|Release| step_kf
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Choose a package | — | [Choose a package](bindings.feature#L4) | [Source](../../README.md#L22) — Release inventory. Package availability alone does not establish runtime parity. | — |
| Choose engine and model inputs | — | [Choose engine and model inputs](bindings.feature#L10) | [Rust](../../crates/ggtts-ffi/tests/c_abi.rs#L943) — C download policy. Python defaults to allowing downloads. | — |
| Render and reuse a C handle | — | [Render and reuse a C handle](bindings.feature#L16) | [Rust](../../crates/ggtts-ffi/tests/c_abi.rs#L47) — Fake engine. No real-model performance or quality result. | — |
| Render with Python | — | [Render with Python](bindings.feature#L22) | [Python](../../crates/ggtts-py/tests/test_doc_examples.py#L20) — Examples run with a fake engine. | — |
| Render with Kotlin | — | [Render with Kotlin](bindings.feature#L28) | [Source](../../android/ggtts/src/test/kotlin/ggtts/BindingTest.kt#L281) — BindingTest.kt host runner. Host JVM and JNI fixture. Android runtime parity is unverified here. | — |
| Stop a C stream | — | [Stop a C stream](bindings.feature#L34) | [Rust](../../crates/ggtts-ffi/tests/c_abi.rs#L85) — Callback ordering and cancellation on the fake engine. | — |
| Stop a Python stream | — | [Stop a Python stream](bindings.feature#L40) | [Python](../../crates/ggtts-py/tests/test_ggtts.py#L122) — Iterator and callback paths on the fake engine. | — |
| Stop a Kotlin stream | — | [Stop a Kotlin stream](bindings.feature#L46) | [Source](../../android/ggtts/src/test/kotlin/ggtts/BindingTest.kt#L293) — BindingTest.kt host runner. Host contract. The same function checks render and stream calls after close. | — |
| Fix invalid C options | — | [Fix invalid C options](bindings.feature#L52) | [Rust](../../crates/ggtts-ffi/tests/c_abi.rs#L1001) — Refused settings, error code and message, no usable handle. | — |
| Fix invalid Python options | — | [Fix invalid Python options](bindings.feature#L58) | [Python](../../crates/ggtts-py/tests/test_ggtts.py#L190) — Parameterised argument and engine refusals. | — |
| Fix invalid Kotlin options | — | [Fix invalid Kotlin options](bindings.feature#L64) | [Source](../../android/ggtts/src/test/kotlin/ggtts/BindingTest.kt#L90) — BindingTest.kt host runner. Host JNI option document validation. | — |
| Free the C handle | — | [Free the C handle](bindings.feature#L70) | [Rust](../../crates/ggtts-ffi/tests/c_abi.rs#L671) — Checks rejection of stale handles. | — |
| Close the Python engine | — | [Close the Python engine](bindings.feature#L76) | [Python](../../crates/ggtts-py/tests/test_ggtts.py#L244) — Checks use after close. | — |
| Close the Kotlin instance | — | [Close the Kotlin instance](bindings.feature#L82) | [Source](../../android/ggtts/src/test/kotlin/ggtts/BindingTest.kt#L194) — BindingTest.kt host runner. Host check uses capabilities after close. The main check also covers render and stream after close. | — |

[Journey source](bindings.json) · [How to update](README.md)

<!-- journey:end -->
