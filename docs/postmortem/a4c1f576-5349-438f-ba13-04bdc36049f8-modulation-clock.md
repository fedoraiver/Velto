# A shared LFO can reverse polarity between aligned tracks

English | [中文](a4c1f576-5349-438f-ba13-04bdc36049f8-modulation-clock.zh.md)

## Trigger and cause

At 48 kHz, route one 20 Hz square wave to two parallel faders and add 1,440 frames of insert latency to one track. The half-cycle lasts 1,200 frames. Both faders used the control value for the same callback frame even though their audio represented different project frames. Summing the compensated tracks could therefore combine opposite gain offsets.

## Correction

[Routing](../../protocol/src/routing/modulation.rs) now propagates the latest input clock to each node and controlled fader. Each earlier input waits by the difference. A late detector delays only the post-fader signal. Pre-fader sends and insert taps retain their original clocks. [The control runtime](../../engine/src/audio/modulation.rs) allocates the delay rings before publication and advances them across fragments. Delays count against the existing routing budget. See also [Detector dependencies during stem isolation](f80a3958-830c-460f-ae5b-f32137486283-modulation-stem-detectors.md).

## Verification

[Routing metadata](../../protocol/src/modulation/tests.rs) checks the two delay lengths, the delay budget and bypass. The [parallel square-wave regression](../../engine/src/audio/modulation/tests.rs) checks both playback and export plans at fragment boundaries. The build compiled that regression without running it. Signal polarity, real-time behavior and rendered output still need audio validation.

On Windows the routing checks passed, including 0 and 1,440 frames of cable delay on parallel paths. The square-wave test compiled and appeared in the test list.
