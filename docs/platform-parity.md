# Windows and Apple Silicon workflow parity

English | [中文](platform-parity.zh.md)

The tables through "Plug-ins and clip editors" describe the MAC02 baseline at commit `b18e3b20d9084111ae89d988eccbd90cf1047e7c`, tree `91ec9d85627170e6fd07c89f2b00777a18bba965`. See "Checks for integrated workflows" for later additions and the [guide](guide.md) for current behavior. For each new comparison, use the same complete checkout on both machines. Passing one selected unit test leaves the workflow's evidence state unchanged.

- **both** records prior evidence on both platforms for the stated scope only. Historical results cannot satisfy a new comparison.
- **shared** identifies shared code that still needs a matched workflow check.
- **gap** identifies a missing platform path or protection. The selected test covers the named part of the workflow.
- **vendor** identifies a dependency on compatible third-party software or hardware.
- **pending** identifies work outside the shared tree. Its related check covers existing behavior only.

Each check key selects an exact Rust test in the [case list](../tools/platform_parity_cases.py). Run `python tools/platform_parity.py` to print the mapping and check for omissions without starting Velto or Cargo. Follow the [user guide](guide.md) and [studio tour](studio.md) for the controls.

## Build, launch and switch projects

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| build | MAC02 | both | Build the engine and GUI locally. | [Apple Silicon binaries](postmortem/0a49b5de-aab2-4041-abcc-dd8d8a364008-portable-snapshot-tags.md) and the Windows build below have separate records. Match commit and tree across hosts. |
| direct | MAC01 | shared | Open a package directly, connect by port, edit, undo and redo. | [Mac GUI revisions](postmortem/9f658bb2-da5e-4863-8a26-8a75d9423e2b-macos-direct-history.md) were observed. The selected test checks launch arguments only. |
| history | MAC01 | shared | Save, reopen and find the same Git head. | [Mac production fixture](../engine/tests/macos_direct.rs) covers redirects and retry. CI runs temporary repository and directory checks only. |
| tags | MAC01 | shared | Tag, retain and restore project snapshots. | [Reserved names](../engine/src/session/version_retention/tests.rs) must fail before Git access on both systems. |
| start | MAC03 | gap | Start without a port, create or open a package, retry or choose a recent entry. | [Start page](../ui/src/start_page.rs) requires Windows. A failed request must keep the choice. |
| sessions | MAC03 | gap | Open several projects and reuse the right session. | [Manager service](../manager/src/main.rs) requires Windows x64. Check package scope and local grants. |
| lifecycle | MAC03 | gap | Show or close the intended session, including headless creation. | [Verified endpoint](../protocol/src/manager.rs) and owner claims need a native counterpart. Never force a close. |
| handoff | MAC03 | gap | Save As opens the confirmed new package. Save a copy keeps the current one. | [Desktop handoff](../ui/src/workbench/project_open/handoff.rs) needs Manager identity checks before switching. |
| association | MAC11 | gap | Open a package from the file manager and respect opt-out. | [Windows registration](../tools/Velto-FileAssociation.ps1) has no app bundle counterpart here. Preserve manual restore consent. |
| distribution | MAC11 | gap | Install a matching set of programs and launch the desktop app. | [Deployment](../tools/Velto-Deploy.ps1) targets Windows. Mac `.app` packaging, signing, installation and release remain untested. |

## Workspaces, files and history

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| access | MAC04 | gap | Bind participants, scope track access, revoke grants and follow selection. | [Simulated actors](../engine/src/session/participants/tests.rs) check revocation. Native peer identity is still required. |
| drafts | MAC04 | gap | Keep or discard only the current actor's draft when closing. | At the baseline, [private storage](../engine/src/session/draft_store/platform.rs) denied production access outside Windows. Tests used a temporary store. |
| recovery | MAC04 | gap | Recover an interrupted workspace or return to the saved version. | [Windows recovery checks](postmortem/fc273f1b-bfc1-49ac-801a-47134331eeab-legacy-draft-recovery.md) cover isolation. The dialog cannot grant publication rights. |
| proposals | MAC04 | gap | Submit, update, withdraw and review a draft or transaction proposal. | [Review controls](../ui/src/collaboration.rs) use current grants. Production binding still depends on Manager. |
| merge | MAC04 | gap | Sync or merge onto the latest package without partial publication. | [Temporary packages](../engine/src/session/drafts/tests.rs) exercise conflicts and retries through simulated sockets. |
| revert | MAC04 | shared | Inspect changes and reverse a transaction, change or commit. | [Dependencies and identifiers](../ui/src/collaboration.rs) must match the reviewed version. |
| packages | MAC05 | shared | Save a portable copy, preserving project identity rules and resource versions. | [Preview and confirmation](../engine/src/session/pack/tests.rs) must agree on destination and grants. Exchange copies both ways separately. |
| collect | MAC05 | shared | Collect media, copy or link originals and repair moved links. | [Synthetic inputs](../engine/src/session/collect/tests.rs) check deduplication. Native links and volume boundaries need separate checks. |
| templates | MAC05 | shared | Save a template and create independent projects from it. | [Template instances](../engine/src/templates.rs) must keep separate identities and histories. |
| backup | MAC05 | shared | List backups and recover a separate package. | [Backup contents](../engine/src/session/backups/tests.rs) include protection changes even when the source text stays the same. |
| resources | MAC05 | shared | Find users, reuse versions and protect resources. | [Resource Manager](../ui/src/resources/tests.rs) waits for engine confirmation. |
| purge | MAC05 | shared | Preview unused data and confirm deletion, including history when requested. | [History deletion](../ui/src/resources/purge.rs) requires separate consent after each preview. |

## Edit and navigate

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| source | MAC05 | shared | Edit source, validate changes, handle external saves and undo safely. | [Revision and disk checks](../engine/src/edit/tests.rs) must preserve untouched text and reject stale writes. |
| language | MAC05 | shared | Use Source completion, hover and diagnostics on an unsaved draft. | [UTF-8 offsets](../protocol/src/source/tests.rs) refer to the original draft. |
| arrange | MAC05 | shared | Select, move and duplicate tracks or placements. Split clips. | [Lane drag](../ui/src/arrangement/tests.rs) snaps and commits on release. Preserve source identity. |
| notes | MAC05 | shared | Draw and edit notes, keys, velocity and quantization in the piano roll. | [Pointer edits](../ui/src/arrangement/piano.rs) must target the intended note and placement. |
| ghosts | MAC05 | shared | Toggle read-only ghost notes and navigate to their source. | [Double-click navigation](../ui/src/arrangement/piano/ghost_notes/tests.rs) must not draw, seek or audition. |
| clipboard | MAC05 | shared | Copy, cut and paste notes across panels. | [Synthetic input](../ui/src/workbench/note_clipboard/tests.rs) checks rebinding and text focus. Native clipboard events need verification. |
| steps | MAC05 | shared | Edit a step grid and paint a range. | [Stroke preview](../ui/src/steps.rs) should commit empty steps in one transaction. |
| tempo | MAC05 | shared | Tap, preview and apply tempo. | [Timed inputs](../engine/src/automation/tap_tempo/tests.rs) check one undo step and write permissions. |
| meter | MAC05 | shared | Edit tempo ramps and meter changes, convert positions. | [Time map](../ui/src/time_map.rs) sends a single staged edit. |
| grid | MAC05 | shared | Change snap and grid spacing between project edits. | [Local steps](../ui/src/workbench/grid_history/tests.rs) must interleave with project undo in gesture order. |
| zoom | MAC05 | shared | Pan, fit and resize a view using wheel gestures or handles. | [Handle drag](../ui/src/zoom/tests.rs) anchors the opposite end. Trackpad delivery remains untested. |
| mix | MAC05 | shared | Select strips, mute or solo, set gain and move mixer nodes. | [Strip controls](../ui/src/panels/mixer/tests.rs) address the clicked channel independently of selection. |
| routing | MAC05 | shared | Patch outputs, sends, sidechains and auxiliary returns. | [Cable drag](../ui/src/patchbay/tests.rs) must commit once to a valid destination. |
| network | MAC05 | shared | Build a parallel chain, save and reuse its graph. | [Graph templates](../protocol/src/network/tests.rs) remap references while retaining routing and bypass. |
| parameters | MAC05 | shared | Inspect parameters, change values and automate the last adjustment. | [Parameter edits](../engine/src/edit/parameter_tests.rs) retain source IDs and history. |
| curves | MAC05 | shared | Draw, link, transform, quantize or detach curves. | [Preview, cancel and commit](../engine/src/session/curves/tests.rs) must survive conflicts without partial edits. |
| transfer | MAC05 | shared | Import shapes, export curves and reuse brushes. | [Temporary transfers](../engine/src/session/curves/io_tests.rs) check round trips and refuse replacement. |
| browse | MAC05 | gap | Browse for media or export destinations and relink sources. | [Native picker](../ui/src/media.rs) is Windows-only. The test checks the relink request. |
| media | MAC05 | shared | Trim, slip, reverse, fade, stretch and warp media clips. | [Warp bounds](../ui/src/media/tests.rs) are checked on both clocks without decoding files. |
| prepare | MAC05 | shared | Inspect waveforms and explicitly prepare or unload a source. | [Mock status](../ui/src/media/tests/preparation.rs) exercises ownership and stale replies. Decoding is outside this check. |

## Desktop and automation

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| settings | MAC05 | shared | Search, persist and reload local settings. | [External edits](../engine/src/settings.rs) must stop stale writes without creating project history. |
| locale | MAC05 | shared | Switch between English and Simplified Chinese. | [Resource loading](../ui/src/locale.rs) checks translation precedence. Native fonts and IME need separate checks. |
| layout | MAC05 | shared | Dock, detach, pin, restore and reset windows and panels. | [Layout round trip](../ui/src/layout.rs) covers saved state. Window stacking and modal dragging need native checks. |
| theme | MAC05 | shared | Customize colors, interface scale and animation. | [Per-panel overrides](../ui/src/theme.rs) must survive reload. |
| custom | MAC05 | shared | Build custom controls and assign actions, shortcuts and menus. | [Restored panels](../ui/src/custom_panels/tests.rs) cannot grant script access. |
| bindings | MAC05 | shared | Edit presets, chords, layers and cleared bindings. | [Preview](../protocol/src/keyboard/presets/tests.rs) honors explicit removal. Verify physical modifiers on each platform. |
| pointer | MAC05 | shared | Rebind mouse actions by context or clear them. | [Targets](../protocol/src/mouse/tests.rs) must be unambiguous and honor removal. |
| keyboard | MAC05 | shared | Play notes with keyboard layers and release the original key. | [Synthetic key events](../ui/src/keyboard/tests.rs) check release ownership across layers and octaves. |
| catalog | MAC05 | shared | Discover engine commands from the palette, scripts or MCP. | Minimal requests from the [schemas](../engine/src/api.rs) must deserialize. The internal Manager command stays private. |
| clients | MAC05 | shared | Use WebSocket, CLI and MCP to query a session and receive errors. | [Mock forwarding](../cli/src/mcp.rs) preserves errors. Separate live clients remain untested. |
| events | MAC05 | shared | Subscribe, filter and resume change events. | [Pagination](../engine/src/automation/events/tests.rs) must progress across filtered rows. |
| automation | MAC05 | shared | Run trusted scripts, preview a batch and commit one edit. | [Conflicting batches](../engine/src/edit/parameter_tests.rs) must leave no partial edit. Python and Node extensions are outside this suite. |
| actions | MAC05 | shared | Install packages, bind actions and revoke access. | [Manifest bindings](../ui/src/extensions.rs) must obey live conditions and revocation. Package installation is untested. |
| rust | MAC06 | shared | Use the Rust SDK for grouped proposals, Wasm or process extensions. | [Wire tests](../sdk/rust/src/wire/tests.rs) cover group rollback. Verify executable selection and packaging separately. |
| native | MAC06 | gap | Load a locally approved native Rust extension. | [Native loader](../engine/src/scripts/rust/native.rs) accepts Windows x64 DLLs. A Mac build and local approval are required. |

## Audio, MIDI and exports

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| transport | MAC07 | shared | Play, pause, stop, seek and use the metronome. | [Drag simulation](../ui/src/arrangement/tests/playhead_drag.rs) checks one seek on release. No playback or clock accuracy test. |
| loop | MAC07 | shared | Set, resize and reset a loop range. | [Loop band](../ui/src/arrangement/tests/mouse_bindings/ruler.rs) checks handle ownership and clamping. |
| realtime | MAC07 | gap | Coordinate foreground, background, sleeping and reserved projects. | [Cross-process reservation](../engine/src/session/realtime.rs) uses a Windows mutex. The other branch always reports availability. |
| devices | MAC07 | shared | Choose inputs, outputs, channels, rate and buffer. Reconnect explicitly. | [Endpoint metadata](../engine/src/audio/devices/tests.rs) must reject ambiguous or changed IDs. Core Audio hardware remains untested. |
| drivers | MAC07 | vendor | Use a device with a suitable low-latency driver. | [Optional ASIO support](../engine/Cargo.toml) does not supply a Mac driver. Check for a compatible device and backend. |
| input | MAC07 | gap | Arm an input and share monitoring without transferring recording rights. | [Simulated permissions](../ui/src/devices/tests.rs) cover shared monitoring. Native input consent and verified desktop access remain open. |
| record | MAC07 | shared | Start, punch, stop or cancel a take from its owning connection. | [Request checks](../ui/src/audio_recording.rs) cover ownership and count-in. No microphone or file capture. |
| interrupt | MAC07 | shared | Keep the recovery notice and selected route after stream loss. | [Simulated loss](../engine/src/session/devices/tests/lifetime.rs) exercises retry without producing or consuming frames. |
| ports | MAC07 | gap | Connect MIDI inputs and outputs, monitor, remember routes and reconnect. | [Automatic access](midi-ports.md) needs a verified desktop. Core MIDI and unplugging remain untested. |
| learn | MAC07 | shared | Learn controller assignments and clear mappings. | [Synthetic events](../ui/src/midi_learn/tests.rs) check stale streams and focus loss. |
| take | MAC07 | shared | Record notes and controller changes as one edit. | [Batch input](../engine/src/session/recording/tests.rs) checks ordering and undo without a port. |
| midi | MAC07 | shared | Import and export MIDI notes, controls, meter and track names. | [File round trip](../engine/src/midi.rs) covers the synthetic fixture. Cross-machine exchange still needs verification. |
| freeze | MAC07 | shared | Consolidate clips, freeze an instrument track and thaw it. | [Package requests](../ui/src/media/tests/preparation.rs) cover freeze and thaw. No offline processing or file rendering. |
| exports | MAC07 | shared | Queue, cancel or retry a mix, batch or aligned WAV and AIFF stems. | [Dialog simulation](../ui/src/exports.rs) checks output requests. Writing and comparing audio files requires separate approval. |

## Plug-ins and clip editors

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| discover | MAC08 | gap | Choose folders and discover VST2, VST3 and CLAP metadata. | [Default paths and probes](../engine/src/plugins/mod.rs) are Windows-specific. The test only constructs requests. |
| scan | MAC08 | gap | Approve, pin, cancel or retry a native scan. | [Mock tickets](../ui/src/plugins/scan/tests.rs) verify cancellation ownership. A native probe worker is missing. |
| insert | MAC08 | shared | Add, replace, reorder, bypass or remove an instrument or effect. | [Placement](../ui/src/plugins/placement/tests.rs) checks identity, role and revision without loading code. |
| parts | MAC08 | shared | Share one instrument across tracks and route its additional outputs. | [Offline state](../engine/src/session/plugin_history/tests.rs) checks shared identity, managed returns and undo. |
| host | MAC08 | gap | Approve, start, stop, restart and isolate a failed processor. | [Worker lifecycle](../engine/src/plugins/host/mod.rs) needs a Mac implementation. A simulated launch checks the instance generation. |
| state | MAC08 | gap | Edit parameters, capture presets and review unsaved state before closing. | [Save errors](../ui/src/wrapper/tests.rs) must leave the editor reachable. Native capture and restore remain open. |
| editor | MAC09 | gap | Show, embed, detach, resize, focus and close the native editor. | [Windows capture](plugin-host.md) and window identity checks need Mac equivalents. No desktop capture in CI. |
| relay | MAC09 | gap | Deliver mouse, wheel, text and keys only to the visible authorized editor. | [Occlusion geometry](../protocol/src/editor_surface.rs) is shared. Platform event delivery and focus loss need native checks. |
| ara | MAC10 | gap | Choose an ARA candidate and open one clip with local approval. | [Clip identity](../engine/src/session/ara.rs) cannot grant access. A Mac document worker is missing. |
| document | MAC10 | gap | Save, bypass, remove and reopen a bound ARA document. | [Editor simulation](../ui/src/wrapper/ara/tests.rs) covers refused edits. Archive exchange and approved processing need separate checks. |
| checkpoint | MAC10 | shared | Wait for synchronous ARA save or removal, then restore the client timeout. | [Temporary loopback peer](../protocol/src/client_tests.rs) supplies synthetic replies. No native editor starts. |
| vendor | MAC08 | vendor | Reopen a project whose processor may be unavailable on Mac. | [Offline identity and state](plugin-history.md) do not make a Windows DLL loadable on Mac. Require a compatible vendor build and state format. |

## Checks for integrated workflows

Each row names one regression. The plug-in checks cover identity, authorization or message handling. They leave startup latency, native view reuse, GPU sharing and vendor behavior unverified. The stretch check covers marker placement. Export checks cover requests and permissions. Audio quality and encoded output require separate verification.

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| midi_chain | MAC07/MD01 | shared | MIDI effect chains | [Stage order, rounding and bypass](../protocol/src/midi_chain/tests.rs). |
| midi_console | MAC07/MD03 | shared | MIDI console and Mackie Control | [Mackie messages at the strip and value limits](../engine/src/session/midi_ports/console/protocol.rs). |
| retrospective | MAC07/DS03 | shared | Retrospective MIDI recovery | [Buffer limits and rejection of injected input](../protocol/src/retrospective.rs). |
| score | MAC05/SC01 | shared | Score editing, printing and MusicXML | [Request one note edit on release and cancel on pointer loss](../ui/src/score/tests.rs). |
| physical_routes | MAC07/AU10 | shared | Physical multichannel inputs and outputs | [Reject duplicate channel assignments and unpinned outputs](../engine/src/audio/devices/tests.rs). |
| transients | MAC07/AU13 | shared | Transient and slice positions | [Reject positions outside the half-open cut](../engine/src/session/media/transients/tests.rs). |
| levels | MAC07/MT01 | shared | Channel and master level meters | [Reset one meter while preserving its live RMS](../protocol/src/levels.rs). |
| vca | MAC05/RT20 | shared | VCA groups | [Restore owned rows and reject stale edits](../engine/src/session/changes/tests.rs). |
| mix_snapshots | MAC05/RT21 | shared | Mix snapshots | [Recall a mix while preserving routing, media and plug-in declarations](../engine/src/session/mix_snapshots/tests.rs). |
| chain_presets | MAC08/P55 | shared | Complete plug-in chain presets | [Default to empty mappings and reject supplied paths or trust](../protocol/src/chain_presets.rs). |
| parameter_macros | MAC05/C16 | shared | Parameter macros | [Check the instance and binding identity without loading the plug-in](../engine/src/format/parameter_macros/tests.rs). |
| batch_relink | MAC05/PK63 | shared | Locate and relink missing media in batches | [Clear a stale preview after revocation at the same revision](../ui/src/media/relink/tests.rs). |
| track_groups | MAC05/RT23 | shared | Group track edits | [Preserve relative gains and reject overflow in any member](../engine/src/edit/track_groups/tests.rs). |
| versions | MAC05/U93 | shared | Track versions | [Switch versions while retaining comments, CRLF and hidden references](../engine/src/edit/track_versions/tests.rs). |
| session_view | MAC05/DS05 | shared | Session view | [Automatic orientation after removing a pin](../protocol/src/session_view.rs). |
| separation | MAC07/DS08 | vendor | Stem separation with UVR6 | [Reject output overrides and keep the original audible by default](../protocol/src/separation.rs). |
| prewarm | MAC08/PW33 | gap | Prewarm workers | [Check the original desktop connection before reuse](../engine/src/session/plugin_host.rs). |
| editor_events | MAC09/PW34 | shared | Editor status events | [Reject late readiness after approval expires](../engine/src/session/plugin_host.rs). |
| editor_reuse | MAC09/PW35 | gap | Reuse hidden editor views | [Reject cancellation with an old ticket after reopening](../engine/src/session/plugin_editor/tests.rs). |
| binary_identity | MAC08/PW36 | gap | Recheck the loaded module | [Distinguish the VST2 class ID from the module fingerprint](../protocol/src/plugins.rs). |
| texture_stream | MAC09/PW37 | gap | Shared editor textures | [Reject a zero nonce or out-of-bounds dimensions](../protocol/src/editor_surface.rs). |
| editor_trace | MAC09/PW38 | shared | Measure editor startup stages | [Restore the outer request when a nested scope ends](../protocol/src/editor_timeline.rs). |
| plugin_trust | MAC08/PW39 | gap | Remember and revoke plug-in trust | [Request revocation of the selected record by ID](../ui/src/preferences/plugin_trust.rs). |
| stretch | MAC07/AU08 | shared | 05 · Pitch shift, stretch and warp | [Marker positions through tempo changes, reverse and Warp](../engine/src/session/media/transients/tests.rs). |
| hosted_freeze | MAC07/F07 | vendor | 06 · Freeze third-party plug-ins | [Check all four local grants before a hosted freeze](../engine/src/session/participants/tests.rs). |
| expression | MAC05/C15 | shared | 16 · MPE expression | [Axis ranges and channel selection](../protocol/src/curves/tests.rs). |
| codecs | MAC07/EX06 | shared | 82 · MP3, FLAC, Ogg and AAC | [Format defaults, bit depths and MP3 sample rates](../engine/src/api.rs). |
| loudness | MAC07/EX07 | shared | 83 · LUFS and true peak | [Loudness options apply to the batch](../engine/src/api.rs). |
| realtime_export | MAC07/EX08 | shared | 87 · Real-time export | [Disconnect or reconnect blocks publication of the old job](../engine/src/exports/realtime.rs). |
| modulation | MAC05/DS07 | shared | 94 · Modular modulation and cross-modulation | [Filtered channels follow the scheduler order](../engine/src/automation/context.rs). |

## Windows changes awaiting integration

| Check | Task | State | Windows workflow | Evidence and limit |
| --- | --- | --- | --- | --- |
| ports | MAC07/MD02 | pending | MIDI plug-in output routing | [Port routing](../engine/src/session/midi_ports/mod.rs) needs ownership and disconnect checks for plug-in events. |
| learn | MAC07/MD04 | pending | Dedicated hardware controllers | Extend [mapping tests](../ui/src/midi_learn/tests.rs) with controller-specific ownership. |
| record | MAC07/AU09 | pending | Simultaneous multitrack recording | Extend [take ownership](../ui/src/audio_recording.rs) to atomic multi-track arming. |
| take | MAC07/AU11 | pending | Loop recording and take lanes | Add pass boundaries and cancellation to [take handling](../engine/src/session/audio_recording.rs). |
| media | MAC07/AU12 | pending | Comping recorded takes | Extend [placement checks](../ui/src/media/tests.rs) to source retention and undo. |
| mix | MAC07/MT02 | pending | Real-time loudness | Check units and reset with synthetic [display values](../ui/src/music_controls/display.rs). |
| mix | MAC07/MT03 | pending | Real-time spectrum | Check bin alignment and stale [display data](../ui/src/music_controls/display.rs). |
| mix | MAC07/MT04 | pending | Phase and stereo analysis | Check left and right identity in [display fixtures](../ui/src/music_controls/display.rs). |
| routing | MAC07/RT19 | pending | Independent control room monitoring | Extend [routing](../protocol/src/routing.rs) checks to monitor and mix separation. |
| routing | MAC07/RT22 | pending | External hardware effects | Check [routing](../protocol/src/routing.rs) with simulated returns and missing hardware. |
| exports | MAC07/EX09 | pending | Simultaneous format export | Extend [request checks](../ui/src/exports.rs) to per-format conflicts and queue entries. |
| freeze | MAC07/F08 | pending | Render in place | Check replacement and undo with [synthetic media](../ui/src/media/tests/preparation.rs) only. |
| routing | MAC07/RT24 | pending | Spatial and surround audio | Verify channel layouts with [routing metadata](../protocol/src/routing.rs). |

## Run and interpret the checks

The [Windows x64 build record](postmortem/2adf464d-293c-4943-a777-5d097607b91b-last-project-client.md) and the Apple Silicon build record above establish earlier build coverage only. The [Windows ARA regression record](postmortem/fe0e2c57-f753-46d7-bba9-5a73101db36a-benchmark-dispatch-visibility.md) also explains why the checks compile examples. For each new comparison use a clean checkout, Git, Python 3.10 or later and native stable Rust with the platform build tools. Use a fresh working environment for the test jobs.

1. Run the static inventory and the [offline checker tests](../tools/test_platform_parity.py) from the repository root.

```sh
python tools/platform_parity.py
python tools/test_platform_parity.py
python tools/test_editor_parity.py
```

2. Run the first command on Windows x64 with MSVC and the second on Apple Silicon. The [runner](../tools/platform_parity.py) checks the operating system, architecture and Rust host. It builds the locked workspace for that host and compiles the tests with `--no-run`. It lists the exact unit tests in the executables Cargo reports for this build and checks each result and the summary. The run fails if a binary is missing, a selector matches no test or the checkout changes. An ignored, repeated or failed test also fails the run.

```sh
python tools/platform_parity.py --batch integration-42 --run windows-x64
python tools/platform_parity.py --batch integration-42 --run macos-arm64
```

3. Put both reports from this run under `target/platform-parity` in a clean checkout of the tested commit. Relative report paths start in the caller's directory. The [CI workflow](../.github/workflows/platform-parity.yml) checks out one event SHA and transfers the two reports automatically.

```sh
python tools/platform_parity.py --batch integration-42 --compare target/platform-parity/windows-x64.json target/platform-parity/macos-arm64.json
```

Choose a new batch ID for every comparison and supply it on both hosts and at comparison time. The example uses `integration-42`. CI uses the run ID and attempt. Mixing attempts fails even on the same commit. Both reports must contain native builds, full commit and tree IDs matching the checkout, every common result and all required platform results. Windows also checks drive paths, folder permissions, Save As handoff and Manager reuse. macOS adds managed recovery, input order, Finder handoff, native formats and device identities, among other checks. Listing a test proves only that it exists. A single host cannot establish parity.

Read `scope` in each report to see which workflows still need verification. Check native interaction, real devices, plug-ins, DSP, playback, actual renders, installation and deployment separately.

## Exchange editor fixtures in both directions

The [editor checks](../tools/editor_parity_tests.py) start a separate temporary engine. Use them only in a test environment cleared for that workflow. On both hosts run `--emit` with the same `--batch` and distinct new paths. Copy each CRLF package and its adjacent `.veltopack.json` to the other machine, keeping the names. There, run `--peer` with the received package path and the same batch. Keep fixtures outside the checkout or in an ignored output directory.

The metadata records the platform, commit, tree, build identity, engine and CLI digests and package digest. The check rejects same-host fixtures, mismatched batches or revisions, incomplete build evidence and changed bytes. Without `--peer` the result covers local checks only. Each receipt verifies one direction. Keep both receiving logs.

## Keep Windows changes visible

Assign new engine commands, desktop actions, panels, mouse targets, keyboard commands and Manager operations to a case in the [case list](../tools/platform_parity_cases.py). The static check compares these declarations with the assignments in both directions. It cannot infer new behavior behind an existing name. Review such changes by workflow, including new formats, permissions, native branches and dependency restrictions.

For a Windows change outside the common tree, add its ID to `FOLLOW_UPS` and a `pending` row to each edition. Choose a related baseline check and specify the missing regression. When integrating it, retain the task ID, add a dedicated exact selector to `COMMON`, update the evidence and replace the pending row. Keep native-only tests in `NATIVE`. Before recording `both`, cite the results and limits for each platform. Review both editions and refresh the translation record for this pair.
