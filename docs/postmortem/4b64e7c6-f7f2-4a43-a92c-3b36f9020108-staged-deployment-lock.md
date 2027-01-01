# Windows denies the move of a verified staging directory

English | [中文](4b64e7c6-f7f2-4a43-a92c-3b36f9020108-staged-deployment-lock.zh.md)

## Symptoms and reproduction

The three binaries passed `--build-info`, then Windows denied the move from `.velto-stage-*` to `target/use`. Rollback restored the previous copy. Publishing the same build again succeeded. To reproduce, keep a staged executable open for reading without delete sharing during the swap.

## Cause and fix

File verification can finish while another handle still prevents a directory rename. We could not identify the original reader. After checking the active copy for exclusive access, retry only the staged move on Windows errors 5, 32 or 33. Wait 40, 80, 160, 320 and 640 ms and recheck the manifest and file hashes before each retry. Stop if the destination reappears. On failure restore the old copy or report the backup path if restoration also fails.

## Checks and limits

The temporary reader reproduced the failure in both Windows PowerShell 5.1 and PowerShell 7. With the fix, a short lock allowed publication and a persistent lock caused rollback to a usable previous set. The fixtures also check refusal to replace an active copy. A persistent lock may prevent removal of temporary files. Never close a user process to force a swap.

Source · [Velto-Deploy.ps1](../../tools/Velto-Deploy.ps1) · [test_deploy.py](../../tools/test_deploy.py) · `f043f0a`

Related cases · [New controls are missing after a successful build](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.md)
