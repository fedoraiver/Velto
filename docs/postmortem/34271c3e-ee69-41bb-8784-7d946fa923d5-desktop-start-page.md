# Double-clicking the desktop opened a terminal and waited for a missing engine

English | [中文](34271c3e-ee69-41bb-8784-7d946fa923d5-desktop-start-page.zh.md)

## Symptom and cause

The deployed debug desktop used the Windows console subsystem. Launching it without arguments also selected port 47351 before the user had chosen a project. Explorer could show a terminal followed by a connection timeout.

## Fix and change in requirements

Use the Windows GUI subsystem in every profile. [Startup](../../ui/src/main.rs) selects the [project page](../../ui/src/start_page.rs) before constructing an editor. Only an explicit port connects directly. The requested standalone [Manager](../../manager/src/main.rs) now starts or reuses a project session after a selection. Only a verified desktop reply for that package closes the page. A failed or lost reply does not automatically repeat creation.

## Verification and limits

Run the `start_page::` tests for launch arguments, recent paths, first-frame controls and handoff. Check subsystem 2 in the built GUI and verify that `--build-info` still works through redirected pipes. The Manager and CLI build checks and the temporary four-program deployment fixtures exercised the new names. A physical Explorer double-click, foreground activation and a real installation upgrade still require Windows acceptance.
