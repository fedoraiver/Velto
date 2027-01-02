# VST3 instruments with only auxiliary audio inputs failed to load

English | [中文](93ddf5a2-8148-4d9b-8e02-16bf8978623f-vst3-auxiliary-only-inputs.zh.md)

## Failure before negotiation

On Windows at `a1cf89c4`, starting Surge XT with no auxiliary routes returned `VST3 stereo bus negotiation (check input and output indices and layouts) failed`. The startup trace showed one audio input, three audio outputs, one event input and no event outputs. Audio input 0 was a `kAux` bus with two channels and no control voltage flag. `getBusArrangement` succeeded with the stereo mask `0x3`.

The [bus plan](../../engine/src/plugins/host/native/bus_plan.h) assumed that the first bus in each direction was a main bus. It reserved input 0 for track audio and rejected the auxiliary declaration with code 6 before calling `setBusArrangements`. The trace establishes no refusal by the processor.

## Separate the SDK layout from track routing

When a device has an event input and only auxiliary audio inputs, keep every audio input in SDK order with its declared layout and private silent buffers. Leave those inputs inactive and reject explicit sidechain requests. The [bridge](../../engine/src/plugins/host/native/bridge.cpp) reports `audio_inputs` as 0 and `instrument` as true, consistent with the [worker status check](../../engine/src/plugins/host/native/status.rs) and [instrument track rules](../../engine/src/plugins/host/plan.rs). The main output and connected buses still require stereo. Reject any main input following an auxiliary input and recheck all declarations, including inactive buses.

For the distinction between SDK indices and packet slots, see [Fixed bus maps rejected sparse plug-in routes](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md).

## Verification and limits

Source review confirmed that the original trace reaches the main bus check and that the new plan skips track input copying for this layout. The standalone [bus plan test](../../engine/src/plugins/host/native/bus_plan_test.cpp) includes `instrumentWithAuxiliaryInputsOnly`. It checks the reported input count, activation, silence, an additional mono auxiliary input, and rejection of missing event input, missing main output, explicit sidechains and changed bus roles.

With the original bridge, Analog Lab V also failed at input 0. Its stereo auxiliary input and event input matched Surge XT's, but it declared one audio output. On Windows x64 Release at `8560eec6`, the bridge built, `velto_vst3_bus_plan_test` exited with code 0 and both VST3 instruments loaded with default routing. The Analog Lab V editor opened. The Surge XT editor failed separately when sizing its hidden frame after attachment. Audio playback remains unverified.
