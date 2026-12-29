# Adapter tests expected files missing from a clean checkout

English | [中文](868219d9-c7e4-45e1-adf7-5c2b2b217fbc-adapter-package-fixtures.zh.md)

## Symptom and cause

The [offline parameter fixture](../../engine/src/session/plugin_history/parameters/tests.rs) copied `Offline.velto` from the adapter directory even though the repository shipped only a package. Setup could fail before the first parameter assertion. The [controls](../../engine/src/session/plugin_history/parameters/runtime/tests.rs) and [editor](../../engine/src/session/plugin_history/parameters/runtime/tests/editor.rs) fixtures also assembled test projects from loose files. Keeping extra state blobs beside the examples made it possible to test different bytes from those a user opened.

## Fix and prevention

The [package helper](../../engine/src/package.rs) unpacks each tracked example into an empty temporary directory. The fixture holds that directory for the session lifetime and opens its internal `project.velto` alongside its state blobs. The adapter manifest remains a separate input to the approval process. Never use a developer's working directory to supply missing test files.

Grouping the three examples with their manifests was a layout request. The missing fixture was a separate defect. Before removing the four duplicate blobs, we compared each one byte for byte with the corresponding package member.

## Verification

With the loose files removed, `adapter_packages_unpack_with_their_referenced_state_blobs` and `bundled_examples_round_trip_with_exact_bytes_and_resource_indices` passed in the [package tests](../../engine/src/package/tests.rs). The offline parameter, simulated control and editor tests passed too. [Example validation](../../tools/example_packages.py) checks the source digest, inventory and each referenced blob's size and SHA-256 digest. These checks did not load native plug-ins or exercise audio hardware.
