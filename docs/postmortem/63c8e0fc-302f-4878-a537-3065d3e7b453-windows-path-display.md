# Windows project paths expose the extended-length prefix

English | [中文](63c8e0fc-302f-4878-a537-3065d3e7b453-windows-path-display.zh.md)

## Symptoms and cause

Hovering over the title of the open Sketch project showed the extended-length Windows prefix before the drive letter. The session list and other panels could show the same prefix. On Windows, path canonicalization in the [Manager](../../manager/src/manager.rs) and [package workspace](../../engine/src/package_workspace.rs) can return paths in this form. The [title bar](../../ui/src/titlebar.rs) and [session list](../../ui/src/sessions/manager.rs) displayed those strings directly.

## Correction and verification

Use the shared [path formatter](../../ui/src/widgets/path.rs) for labels, tooltips and notices that show already resolved paths. It presents extended drive and UNC paths in familiar Windows form, with the drive or network share intact. It preserves other namespaces and leaves the original path in session state and requests.

All 38 targeted UI tests passed on Windows. The two formatter tests cover drive paths with Unicode, network shares, ordinary and relative paths, and Windows device and volume paths. The run used simulated UI state. The installed desktop's tooltip has not been rechecked visually.

## Follow-up on plug-in tooltips, messages and editable paths

The [picker](../../ui/src/plugins/placement/picker.rs) and [browser](../../ui/src/panels/plugin_browser.rs) still inserted the raw module path into multiline hints, including the disabled variants. Failed modules, completed exports, recovered backups and curve exports could expose the same prefix. An ordinary string could be used for both identity and display. Binding an editor to that string also exposed the raw spelling. Overwriting the string on every frame would silently change the next request.

[UiPath](../../ui/src/widgets/path.rs) formats a single path by default. Use its raw value for identity and I/O. The shared path fields edit the visible text and preserve untouched values, including unchanged media grants. Format each path before composing a message. The [plug-in folder diagnostics](../../ui/src/plugins/folders.rs) parse only the two known error forms from the [engine](../../engine/src/plugins/folders.rs). Leave arbitrary text, source, and JSON intact.

The [CI check](../../tools/check_ui_paths.py) detected the original bypasses in the picker, browser, failed module list, export notification, recovery notice and curve transfer. The updated GUI passed the check and its [positive and negative fixtures](../../tools/test_ui_paths.py). This syntax check follows common names and local aliases. It cannot infer every path carried by an arbitrary string.

The `ui_path_` simulations cover [enabled and disabled hover](../../ui/src/plugins/placement/tests.rs), [recent project selection](../../ui/src/start_page/page.rs), [backup recovery](../../ui/src/workbench/project_open/window_drag.rs), [media grants](../../ui/src/workbench/project_open.rs), and [message history and bubbles](../../ui/src/notifications/tests.rs). The integrated Rust simulations passed on Windows. The path checker reported no violations. The installed desktop has not been inspected visually.
