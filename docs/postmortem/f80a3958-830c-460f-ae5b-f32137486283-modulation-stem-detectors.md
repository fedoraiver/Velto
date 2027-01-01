# Stem isolation can drop an envelope detector

English | [中文](f80a3958-830c-460f-ae5b-f32137486283-modulation-stem-detectors.zh.md)

## Trigger and cause

A stem uses a fader controlled by an envelope on another bus, possibly through a second modulator. Following only the audible path and sidechains drops the detector or its upstream source. Restoring clips late in the exporter would also let the source set differ from the one checked before export and on retries.

## Correction

[Routing and isolation](../../protocol/src/routing.rs) traverse active modulation dependencies in reverse order alongside sidechain admission. A needed detector retains its upstream signal and required insert prefix. Its separate dry output stays disconnected. A pre-only send skips the source fader's dependencies. Bypassed and zero-depth cables still participate in cycle checks but grant no additional access. See [Aligning a shared LFO across tracks](a4c1f576-5349-438f-ba13-04bdc36049f8-modulation-clock.md).

## Verification

[The stem metadata regression](../../protocol/src/modulation/tests.rs) compares sources, channels, required strips, insert counts and dry edges for both isolation modes and a bypassed link. This covers the sets shared by admission and rendering. Plug-in execution, retries and actual stem output remain untested.

The Windows metadata check passed. Isolating the controlled strip kept the upstream track and detector without the detector's dry output. Isolating the pre-fader send or bypassing the control dropped their insert requirements.
