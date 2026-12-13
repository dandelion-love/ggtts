# Fold5 trace overhead

The default settings and source plan matched within all four pairs. The largest increase in reported first handoff was 0.5 s. The largest increase in engine time was 1.22 s. Four pairs do not establish a stable cost or exclude a slowdown.

The initial attempt stopped when a saved read replayed. The second attempt first confirmed the cache entry, then forced synthesis with **Render again** for each measurement. Each measured interval contains exactly one native start and one native end. An enabled arm requires a complete trace. A disabled arm must have no trace. Source widths come from the native start log in both arms and include punctuation. The table follows execution order.

| Arm | Source widths | First handoff (s) | Engine (s) | Total wall (s) |
|---|---|---:|---:|---:|
| shortText pair 1 trace-off | [7, 8] | 4.1 | 4.18 | 9.679 |
| shortText pair 1 trace-on | [7, 8] | 4.6 | 4.48 | 10.124 |
| shortText pair 2 trace-on | [7, 8] | 4.0 | 4.08 | 9.486 |
| shortText pair 2 trace-off | [7, 8] | 4.0 | 4.11 | 9.627 |
| size 100 hk-100-b pair 1 trace-on | [14, 17, 22, 27, 18] | 6.5 | 17.67 | 35.968 |
| size 100 hk-100-b pair 1 trace-off | [14, 17, 22, 27, 18] | 6.6 | 16.45 | 35.302 |
| size 100 hk-100-b pair 2 trace-off | [14, 17, 22, 27, 18] | 6.6 | 16.29 | 35.349 |
| size 100 hk-100-b pair 2 trace-on | [14, 17, 22, 27, 18] | 6.7 | 16.56 | 35.477 |

Fold5, Android 17, ggml CPU and LiteRT GPU FP16. The flow cooled 404 s to 32.2 °C battery and 33.0 °C processor. The temporary test build at c8dc4ee6 used the reader from dd3c83f9 with a trial-only benchmark export allowance. Native source was 9d6c4e6d. The app handoff is rounded to tenths of a second. Neither handoff nor the engine clock measures speaker presentation. Timing includes run-to-run variation and the cost of displaying diagnostics.
