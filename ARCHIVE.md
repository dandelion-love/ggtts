# Archived ggtts branches, December 2026

This branch preserves the original commit history for the work below. Each link opens the original tree, including its tests and evidence. No archived patch has been applied to the integration branch by this operation. Issue status is tracked separately.

Use the commit ID to inspect or recover a branch. For example, to restore the cancellation test in a fresh local branch, run the following commands.

~~~sh
git fetch origin archive/retired-2026-12
git switch -c recovered-cancellation 791f2b82748e5ce77c6f834a09134217584ddc56
~~~

For another entry, choose a new local branch name and substitute its commit ID. Start new work from the current integration branch and review individual changes before carrying them over.

| Previous branch | Original commit | Work |
| --- | --- | --- |
| [evidence/issue-1005-screens](https://github.com/dandelion-love/ggtts/tree/5c0f3950840163bc85187b47e80aeec081ac2579) | 5c0f3950840163bc85187b47e80aeec081ac2579 | [#1005](https://github.com/dandelion-love/ggtts/issues/1005) · Fold5 read chart images cited by commit in the completed issue. |
| [gtd/issue-1291](https://github.com/dandelion-love/ggtts/tree/4a36af3044cd0f65b1bf27c7e4622d5213d2a982) | 4a36af3044cd0f65b1bf27c7e4622d5213d2a982 | [#1291](https://github.com/dandelion-love/ggtts/issues/1291) · VoxCPM graph reuse probe. No change to the product defaults. |
| [gtd/issue-1291-time](https://github.com/dandelion-love/ggtts/tree/034fe91533f3b4a35035fbd5fa40e66f20e880cf) | 034fe91533f3b4a35035fbd5fa40e66f20e880cf | [#1291](https://github.com/dandelion-love/ggtts/issues/1291) · Time projection reuse probe held out of the product branch. |
| [gtd/issue-1379](https://github.com/dandelion-love/ggtts/tree/1e30e3a006a52e063b4a776d8144bf0af8fe8522) | 1e30e3a006a52e063b4a776d8144bf0af8fe8522 | [#1379](https://github.com/dandelion-love/ggtts/issues/1379) · Encoder tap probes with no repeatable improvement. Timing review remains separate. |
| [gtd/issue-510](https://github.com/dandelion-love/ggtts/tree/791f2b82748e5ce77c6f834a09134217584ddc56) | 791f2b82748e5ce77c6f834a09134217584ddc56 | [#510](https://github.com/dandelion-love/ggtts/issues/510) · Unintegrated cancellation capability and real engine test. Further verification remains open. |
| [gtd/issue-556](https://github.com/dandelion-love/ggtts/tree/1466a8e92efe3ab50094724ed337213e0f6dc496) | 1466a8e92efe3ab50094724ed337213e0f6dc496 | [#556](https://github.com/dandelion-love/ggtts/issues/556) · Supplementary null output checks beyond the original diagnostics PR. |
| [gtd/issue-600](https://github.com/dandelion-love/ggtts/tree/007c84f96b4190d8ce01626d3d13d35a903fc61f) | 007c84f96b4190d8ce01626d3d13d35a903fc61f | [#600](https://github.com/dandelion-love/ggtts/issues/600) · Second Fold5 profile and thermal logs. The smaller model still needs its own measurement. |
| [gtd/issue-907](https://github.com/dandelion-love/ggtts/tree/6ced9f5675dfae17cabbeecec5f0760602a18636) | 6ced9f5675dfae17cabbeecec5f0760602a18636 | [#907](https://github.com/dandelion-love/ggtts/issues/907) · Additional boundary test for a completed adaptive playback issue. |
