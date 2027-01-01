# Can Velto send audio through FL Studio native effects and back?

English | [中文](fl-external-fx.zh.md)

**FL Studio VSTi Multi cannot process audio as a direct insert in Velto.** Two local connections may allow a stereo round trip through standalone FL Studio. This proposal treats that route as an optional external effect. Velto has no managed FL return today. The assessment draws only on documentation and source code. Plugin compatibility, isolation, timing, sound and exports remain unverified.

## Where audio can enter

[Image-Line's plugin manual](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm) describes MIDI control and transport synchronization from the host and up to 16 stereo outputs from FL Studio. Multi has no documented general-purpose host audio input. There is no supported way to feed a Velto clip, instrument output or bus into an FL effect through those pins. The [Mixer's external inputs](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm) come from an audio device. Assigning a Mixer output cannot create an input.

[Velto's Windows x64 host](plugin-host.md) can load compatible VST2 DLLs directly. The [Multi setup](fl-studio.md) requires a MIDI instrument with zero audio inputs. Other VST2 devices may expose audio inputs, including sidechains. A connection requires actual input pins on the target instance. Velto's [shared instrument parts](../engine/src/edit/parts.rs) associate MIDI tracks with instrument outputs. Specifying a Mixer insert number on a part creates no audio input.

## Candidate stereo insert

[Blue Cat's Connector](https://www.bluecataudio.com/Products/Product_Connector/) offers a Windows x64 VST3 build. [FL Studio supports VST3 effects](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins_supported.htm). The [Connector manual](https://www.bluecataudio.com/Doc/Product_Connector/) describes remote processing with one bidirectional insert and two instances in the processing application. For a first design, keep all three on one machine. The letters below identify two distinct `LOCAL HOST` ports.

| Stage | Proposed signal path |
| --- | --- |
| Velto before the insert | Route the source through any earlier Velto effects to Connector SEND on A. The same instance receives on B. |
| Standalone FL Studio | On a dedicated Mixer track, put Connector RCV on A first, then the FL native effects in slot order, then Connector SEND on B. Leave other inputs, sends and the route to Master disconnected. |
| Velto after the insert | Route Connector RCV on B through later Velto effects and the fader into the mix. Suppress direct `Thru` and listen to the return once. |

FL processes [effect slots](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_plugin.htm) from top to bottom. The sender taps the result before the track fader. Whether FL keeps this isolated chain active with no conventional input or Master route needs verification. For parallel reverb, keep one dry path in Velto and put the insert on a separate return with the reverb fully wet. Never send that return back to A.

If direct hosting works with the installed Multi build, a second design could keep A, place the receiver and native effects inside that FL instance, and return through one dedicated Multi output instead of B. It would require explicit scheduling from the sending track through the instrument to the return. An ordinary instrument graph could process FL before the sender, adding a block or losing data. Defer this design until both hosting and processing order are verified.

The Connector ASIO driver offers another possible FL endpoint on Windows. It depends on an incoming Connector stream and would change FL's device selection. [VB-CABLE A and B](https://vb-audio.com/Cable/) provide two independent virtual devices, one per direction. Both alternatives require driver and routing checks. [Velto input monitoring](devices.md) can feed a track back into the master even while stopped. Sending that master to FL would close the loop. Exclude system mix capture, default-device changes and automatic monitoring from the design.

## Conditions for a private return

- **Endpoints.** Require explicit local approval for the source, destination and both directions. Disable network forwarding, MIDI and clock transmission. Connector accepts the first sender on a listening port. A port number alone cannot authenticate a peer. Require evidence of loopback-only binding and session ownership before claiming privacy. If those guarantees are unavailable, keep Connector a manual experiment and evaluate a dedicated bridge with access restricted to the approved session.
- **Feedback and faults.** Model both legs as one ordered insert. Reject any route from its output back to its input, including indirect sends through buses or Master. FL's internal feedback checks cannot see the whole path. On a missing, late or wrong return, discard stale data, report the failure and use aligned dry audio for a serial insert or silence for a parallel return. Never block the audio callback. Velto cannot infer a lost external connection from a healthy plugin worker alone.
- **Latency.** Include both transfers, buffering, FL processing and the Velto worker. At 48 kHz, each [live worker group](../engine/src/plugins/host/shared.rs) reports a total `latency_frames` that includes the plug-ins' native delays and 512 pipeline frames, or about 10.67 ms of pipeline delay. Connector estimates delay and warns of possible one-buffer misalignment. Match rates and block sizes where possible. Compensate once, allowing for any delay already reported. Check drift, dropouts and dry/wet phase alignment separately.
- **Licenses and trust.** The user supplies [FL Studio](https://support.image-line.com/action/knowledgebase?ans=666), rights to each [native effect](https://support.image-line.com/action/knowledgebase?ans=504) inside FL and a [Connector license](https://bluecataudio.com/Legal/Terms/). The demo limits instances and periodically bypasses processing. Bundle no binaries or credentials. A saved project grants no launch or connection rights. Velto's local worker approval covers neither the FL session nor its plugins.

## Offline export decision

Treat the round trip as live only. The manual's remote-processing example warns about real-time streaming. [Connector 1.5 added optional synchronous bounce](https://www.bluecataudio.com/Blog/tip-of-the-day/connector-adds-offline-bounce-render-and-freeze-support/) for Localhost and Network, disabled by default. It can wait for a missing peer on every block. An application tied to a device can still run at real-time speed, and reported latency can change.

Velto's [offline worker](../engine/src/plugins/host/offline.rs) needs fresh approval and frozen plugin state. A Connector snapshot cannot freeze the remote FL project, its routing or effect tails. A future managed insert should reject dependent mixes and stems before export until those dependencies are reproducible. Generic plugin hosting provides no such detection today. A separately verified, time-aligned recording of the wet return, including its tail, could replace the live path in a project copy.

## Next checks without audio

1. Compare vendor documentation and existing metadata for the exact builds, bus layouts, port binding, peer identification and licensing. Record unknowns. Reject a private connection if ownership cannot be established.
2. Use mock route descriptions to accept the serial and parallel examples and reject port reuse, reversed endpoints, duplicate dry paths and cycles through Master. Verify that opening a project or undoing an edit cannot grant access.
3. Use only frame numbers and simulated replies to check latency accounting, missed deadlines, stale replies after seek or reconnect, and both fallback policies. Confirm that an unresolved return blocks dependent exports and leaves unrelated stems eligible.

These checks require no installation, plugin loading, FL launch, device access, DSP or rendering. Passing them would justify a separate decision on runtime evaluation.
