# Windows project paths expose the extended-length prefix

English | [中文](63c8e0fc-302f-4878-a537-3065d3e7b453-windows-path-display.zh.md)

## Symptoms and cause

Hovering over the title of the open Sketch project showed the extended-length Windows prefix before the drive letter. The session list and other panels could show the same prefix. On Windows, path canonicalization in the [Manager](../../manager/src/manager.rs) and [package workspace](../../engine/src/package_workspace.rs) can return paths in this form. The [title bar](../../ui/src/titlebar.rs) and [session list](../../ui/src/sessions/manager.rs) displayed those strings directly.

## Correction and verification

Use the shared [path formatter](../../ui/src/widgets/path.rs) for labels, tooltips and notices that show already resolved paths. It presents extended drive and UNC paths in familiar Windows form, with the drive or network share intact. It preserves other namespaces and leaves the original path in session state and requests.

All 38 targeted UI tests passed on Windows. The two formatter tests cover drive paths with Unicode, network shares, ordinary and relative paths, and Windows device and volume paths. The run used simulated UI state. The installed desktop's tooltip has not been rechecked visually.
