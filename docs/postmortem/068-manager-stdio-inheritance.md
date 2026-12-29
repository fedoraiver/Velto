# 068 · A manager reply arrives promptly but the caller times out

English | [中文](068-manager-stdio-inheritance.zh.md)

## Symptom and cause

On a cold Windows start, `--manage` returned its JSON in 0.14 s. A caller reading until EOF waited almost 46 s while other requests kept the manager alive. Even with null standard streams and `CREATE_NO_WINDOW`, the child inherited extra pipe handles. A three-second sleeping child reproduced the delay without Velto.

## Correction

Before spawning descendants, `isolate_standard_pipes` in `engine/src/manager.rs` clears inheritance on redirected standard pipes. Keep the handles open for the current request. Apply this to the management client and the managed engine startup channel. See `ac8c6d4`.

## Regression and limits

Run `python -B tools/managed_session_tests.py -v` with no active manager from this build. The first captured list must finish in 15 seconds, before the 30-second idle exit. Measure the first line and EOF separately. A warm manager alone misses this defect.
