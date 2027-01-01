# Register workflow checks when integrating commands and panels

English | [中文](eb84e3a2-4100-4e30-8e22-66800e0eb8b4-platform-workflow-inventory.zh.md)

## What failed

After the platform merge, running `python tools/platform_parity.py` without arguments stopped at 26 unassigned command variants. Checking the other declarations separately found four keyboard actions and two panels without assignments. The engine builds had passed because the compiler does not read the Python inventory.

## Cause and correction

The feature branches added declarations while the [workflow tables](../platform-parity.md) still linked those tasks to older, related checks. The inventory stops on its first mismatch. Check every declaration family when several branches land together. Give each integrated task its own full test name in the [case list](../../tools/platform_parity_cases.py), assign its commands, actions and panels to that key and keep the task ID in both tables. Add the retrospective MIDI task to the follow-up list as well. Keep platform-specific limitations explicit.

## Verification

The static inventory passed with 113 shared test selectors, including 30 integrated tasks. Thirteen follow-ups still have only related checks. All 14 [inventory and comparison tests](../../tools/test_platform_parity.py) passed, including checks that the score, retrospective MIDI and session view controls retain their task IDs. The tests use synthetic reports. Listing a selector does not verify native behavior. A full comparison still needs [matching reports](68861784-1f84-4e04-963a-dd8492b85509-parity-report-batch.md) from both platforms.
