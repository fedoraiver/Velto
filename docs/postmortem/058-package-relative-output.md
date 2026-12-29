# 058 · New projects and exports prevent the package from closing

English | [中文](058-package-relative-output.zh.md)

## Symptom and cause

A relative output inherited the internal source path. Even an unrelated file there correctly blocks saving and cleanup because it is outside the verified package inventory.

## Correction

Use [the outer path](../../engine/src/session/managed.rs) as the output base. Pass it to the Sessions page too. Check explicit paths before writing. Keep the private project path for parsing and resource resolution.

## Regression and limits

`new_project_creates_a_velto_file_beside_the_package_with_explicit_grants` checks the request. `package_session_guards_private_files_and_reopens_without_external_media` checks the writer boundary. No actual export was rendered.
