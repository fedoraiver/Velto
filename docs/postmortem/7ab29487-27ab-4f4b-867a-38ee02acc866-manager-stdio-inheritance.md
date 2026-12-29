# A manager reply arrives promptly but the caller times out

English | [中文](7ab29487-27ab-4f4b-867a-38ee02acc866-manager-stdio-inheritance.zh.md)

## Symptom and cause

On a cold Windows start, `--manage` returned its JSON in 0.14 s. A caller reading until EOF waited almost 46 s while other requests kept the manager alive. Even with null standard streams and `CREATE_NO_WINDOW`, the child inherited extra pipe handles. A three-second sleeping child reproduced the delay without Velto.

## Correction

Before spawning descendants, `isolate_standard_pipes` in `engine/src/manager.rs` clears inheritance on redirected standard pipes. Keep the handles open for the current request. Apply this to the management client and the managed engine startup channel. See `ac8c6d4`.

## Regression and limits

Run `python -B tools/managed_session_tests.py -v` with no active Velto manager for the current Windows user. The pipe name includes the user SID, so another build can already own it. The automated check gives the whole `list_sessions` call 15 seconds, less than the 30-second idle timeout. In a separate cold-start probe on Windows, the JSON line and EOF were both available after 0.19 s with the fix. The earlier 46 s included other requests that kept the manager alive. These timings describe single runs. A warm manager alone misses the defect.
