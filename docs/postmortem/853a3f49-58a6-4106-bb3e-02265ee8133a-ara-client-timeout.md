# ARA edits can complete after the client stops waiting

English | [中文](853a3f49-58a6-4106-bb3e-02265ee8133a-ara-client-timeout.zh.md)

## Trigger and evidence

A Windows test used a temporary package with a generated one-second mono signal and only the PitchNet VST3 bundle. An immediate save after opening returned a capture recheck error. The placement still had no archive reference. On a separate diagnostic run, saving two seconds after opening produced a checked archive and companion state. The same instance reopened and bypass succeeded. The client then reported Windows socket error 10060 on removal. Inspection of the isolated working copy showed that the binding had already been removed. The source WAV digest was unchanged.

## Cause and change

The [protocol client](../../protocol/src/lib.rs) used its eight-second socket read timeout for every ARA edit. [Session checks](../../engine/src/session/ara.rs) can request a synchronous checkpoint before closing, changing or removing a binding. A [single worker checkpoint](../../engine/src/plugins/host/ipc/ara.rs) already permits fifteen seconds. A timeout alone cannot establish whether a change was published. Read the current revision and binding before deciding whether to retry.

Use the existing long file-operation timeout for `edit_ara_clip` and restore the previous socket timeout after the exchange. Status queries retain their ordinary limit. The worker deadline, authorization and state checks are unchanged. The client never resends the edit automatically.

## Verification and limits

The Windows workspace built at `b18e3b20`. The protocol regression and 27 selected engine tests passed. The [loopback test](../../protocol/src/client_tests.rs) delays a reply beyond a shortened ordinary timeout and checks that the previous timeout is restored after a valid reply and malformed JSON.

The exact contribution of each native operation to the delayed reply is unknown. The earlier capture failure remains unexplained. A successful sample after a delay does not establish a required wait or justify accepting unchecked state. The updated client still needs confirmation with the native plug-in and a fresh process restoring the archived project.
