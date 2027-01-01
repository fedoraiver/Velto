# New projects and exports prevent the package from closing

English | [中文](d8c36840-99ae-40e1-a3de-59105f68a11c-package-relative-output.zh.md)

## Symptom and cause

A relative output inherited the internal source path. Even an unrelated file there blocks saving and cleanup because the verified package inventory excludes it.

## Correction

Use [the outer path](../../engine/src/session/managed.rs) as the output base. Pass it to the Sessions page too. Check explicit paths before writing. Keep the private project path for parsing and resource resolution.

## Regression and limits

The original check was `new_project_creates_a_velto_file_beside_the_package_with_explicit_grants`. With package-only creation in `61fde755`, [file_new_creates_only_packages_beside_the_current_package](../../ui/src/workbench/project_open.rs) checks the destination and explicit media grants. `package_session_guards_private_files_and_reopens_without_external_media` checks the writer boundary. No actual export was rendered.
