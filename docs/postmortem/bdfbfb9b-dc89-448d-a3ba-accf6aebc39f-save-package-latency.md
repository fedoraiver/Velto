# Repeated Git launches delayed package saves

English | [中文](bdfbfb9b-dc89-448d-a3ba-accf6aebc39f-save-package-latency.zh.md)

## Trigger and measurements

On a Windows debug build of `a1cf89c4`, add a track to an isolated copy of Sketch and press Ctrl+S. During static discovery, five intervals from the S key press to the observed change in the outer package's modification time were 946.6, 690.1, 732.7, 840.9 and 719.3 ms. The median was 732.7 ms. This measures package replacement, which precedes the desktop confirmation.

Separate samples during compilation took 3,326 and 3,725 ms. With existing history, seven successive Git processes ran before replacement and one afterwards. Each lasted 267–535 ms. The process lifetimes accounted for most of the delay in these samples. Keep compilation and discovery conditions separate when comparing runs.

## Cause and correction

[Git preparation](../../engine/src/session/version_git.rs) launched separate commands to enumerate refs, list the tree, read the blobs, import new blobs, build the tree, write the commit and reserve the publication refs. The [runner](../../engine/src/session/version_git/runner.rs) also validates the repository for every launch.

For a loose main ref with no packed refs or recovery evidence, the [snapshot reader](../../engine/src/session/version_git/tree.rs) uses one [git cat-file batch](https://git-scm.com/docs/git-cat-file) to check the commit type, complete ordered tree, file modes, names, sizes and every blob against the original package. Missing or unusual refs still go through Git's ref enumeration and recovery checks. One [git fast-import stream](https://git-scm.com/docs/git-fast-import) writes the objects for the new version and, when needed, its initial parent. It uses a random temporary branch name and resets it before finishing. The two reference transactions still reserve the candidate before package replacement and advance main afterwards.

The [managed save](../../engine/src/session/drafts/publish.rs) also built a sparse checkout and encoded the same candidate twice. [Publication](../../engine/src/package_workspace/draft/publish.rs) now binds the immutable edits, target inventory and complete preview digest to the original package version. It writes the preview bytes once and rechecks the shared files, staged file and original before replacement. Keep these checks when optimizing saves, including [source verification for direct saves](9fe6ce27-bbf6-44bd-b36b-d6e727f49874-direct-save-source.md) and [Windows file identity checks](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.md).

## Verification and limits

[History tests](../../engine/src/session/version_git/tests.rs) limit Git preparation to three launches for a first save and an ordinary subsequent save. They also cover interrupted imports, existing refs, malformed trees, changed HEAD, packed refs, repeat saves and recovery. [Workspace tests](../../engine/src/package_workspace/draft/tests/history.rs) check one candidate checkout, changed media, mismatched history, retry and rejection of stale or unrelated previews.

**Windows desktop.** In a separate integration comparison, each debug build used its own isolated copy of Sketch. Each of five trials added a track with **+ Track** and saved with Ctrl+S. Both intervals start at the S key press. The package timestamp change indicates replacement. The asterisk disappearing from the window title indicates that the desktop has cleared the unsaved state.

| Interval (ms) | Sample | `a1cf89c4` | `bd04a3b6` |
| --- | --- | ---: | ---: |
| S to observed package replacement | First save | 1,728.6 | 712.5 |
| S to observed package replacement | Median of the next four | 1,561.8 | 457.85 |
| S to observed package replacement | Median of all five | 1,569.2 | 493.1 |
| S to asterisk disappearing | First save | 1,984.2 | 871.0 |
| S to asterisk disappearing | Median of the next four | 1,813.7 | 601.0 |
| S to asterisk disappearing | Median of all five | 1,884.1 | 626.0 |

The original build launched nine Git processes on the first save and eight on each later save. The integrated build launched four each time, three before replacement and one afterwards. Static discovery overlapped the two runs differently, so these observations cannot isolate the effect of the code change under controlled load.

**Native arm64 macOS.** Each build used five independent three-track packages. After adding a track, the client measured the `save_package` round trip over a real stdio MCP connection. These timings exclude keyboard input and desktop updates.

| Median round trip (ms) | `a1cf89c4` | `bd04a3b6` |
| --- | ---: | ---: |
| Five first saves | 162.758 | 107.597 |
| Eight subsequent saves | 110.611 | 74.000 |

On `bd04a3b6`, all 107 targeted engine tests passed without audio output. The run covered 13 Git history tests, 8 retention tests, 45 package draft tests, 40 session draft tests and 1 direct save test. All six temporary history repositories from the MCP run passed `git fsck --full --strict`. Parent links across 22 commits and the digests of package bytes reconstructed from three parts also matched. Save latency for large media packages and during interruption recovery remains unmeasured.
