# Changing an offline CC table can redirect a saved macro

English | [中文](ebde4f25-17a8-46c7-9f23-f82ed44a8ba1-macro-cc-mapping-identity.zh.md)

## Trigger and cause

Bind a macro to CC 11. Keep the instance, adapter registration and read and write endpoints fixed. Replace the approved table with one that exchanges entries 126 and 127. The original [macro binding](../../engine/src/session/parameter_macros.rs) identified the endpoints but omitted the table. An old request for 127 could store 126. The replacement table also decodes 126 as 127, so a successful round trip alone cannot detect the change.

## Fix

Include the digest of all 128 entries in order when computing `macro_binding_id`. The [offline adapter](../../engine/src/session/plugin_history/parameters/runtime.rs) supplies the table to that calculation without changing the public `write_source` row. Keep the binding separate from permission. Recheck live routes and detached replacements before publishing, including on each attempt to replace the project file. Validate all affected instances before storing the first new snapshot.

When the binding changes, inspect the new route and [bind the target again](../parameter-macros.md). A host restart may change a generation in an address. A saved reference can resolve again only under a current independent grant with matching persistent identity. New bindings must name the current generation.

## Checks and limits

The [CC replacement test](../../engine/src/session/plugin_history/parameters/runtime/parameter_macros.rs) compares the two tables with identical registration and endpoints. It checks direct writes, preview, transaction, remapping, both history stacks and the bytes after rebinding. The [multi-instance tests](../../engine/src/session/parameter_macros/tests.rs) inject denied access, a detached route change, a failed write and incorrect readback. The fixtures use synthetic state and no vendor code.

The CC replacement and multi-instance checks passed on macOS arm64. The tests used temporary projects and never opened the user's settings. Native hosts, physical MIDI devices and Windows remain untested in this run.
