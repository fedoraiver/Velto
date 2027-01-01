# Build a local Velto app on Apple Silicon

English | [中文](macos-app.zh.md)

## Build and check the bundle

Use Python 3.10 or newer, Git, the Xcode command line tools, a native stable Rust toolchain and the locked dependencies already available offline. From the repository root, choose a new output path in an existing directory.

```sh
python3 tools/package_macos.py --output ./Velto.app
python3 tools/package_macos.py --verify ./Velto.app
```

The [packager](../tools/package_macos.py) runs one offline, locked Cargo build. By default it places `Velto.app` beside the executables Cargo reports. Relative output and verification paths start in the caller's working directory. Use `--release` for Cargo's optimized profile. The packager never overwrites an existing destination. If a check fails, correct the cause and rebuild all four programs together.

The app starts `Contents/MacOS/velto-gui`. Keep `velto-manager`, `velto-engine` and `velto-cli` beside it. The Manager verifies the adjacent programs and the managed desktop's identity. Copying individual executables between bundles can break these checks. The bundle contains no external plug-ins or Windows DLLs.

`--verify` checks the local layout, Mach-O architecture, minimum macOS version, build ID, timestamp, file hashes, Finder handlers, document declaration and localizations without running Cargo or Velto. It also checks that the engine's embedded `__TEXT,__info_plist` contains `org.velto.engine` and the same English microphone purpose as the app. These [static checks](../tools/test_package_macos.py) catch a mixed or incomplete build. They cannot authenticate the publisher or prove that macOS will deliver events or grant access.

## Open and reopen projects

- Open Velto without a package to reach the start page. Reopening the running app requests focus for its root window without repeating the last project request.
- In Finder, choose **Open With** and then **Velto** for a `.veltopack` file. Velto registers as an alternate editor for this file type. To change or restore the default, choose **Get Info**, select the app under **Open with** and use **Change All**. Velto does not reset this preference on launch.
- The [Finder event handler](../ui/src/start_page/finder.m) queues existing packages for the [desktop handoff](../ui/src/start_page/finder.rs). The [Manager](../manager/src/manager.rs) can reuse a matching session or open a separate window. An existing editor stays on its original session. Neither a bare `.velto` file nor a directory is a project entry point.
- The request supplies only `open_session`, the absolute package path and `desktop: true`. It never creates a missing package, claims ownership or forwards credentials, settings or media folder approvals. A session with different media approvals may refuse reuse. The start page waits for a confirmed desktop for the same package. If the reply never arrives, check **Sessions** in **Settings** before retrying.

## Microphone access and release prerequisites

The app provides `NSMicrophoneUsageDescription` in [English](../assets/locales/macos/en.lproj/InfoPlist.strings) and [Simplified Chinese](../assets/locales/macos/zh-Hans.lproj/InfoPlist.strings). Velto uses the microphone to monitor and record inputs you arm. macOS controls consent. Opening a project does not grant access to an input, script, plug-in or external media folder.

Before distributing a build, verify Finder delivery on cold launch and while running, session reuse, focus, the default app choice and microphone consent and denial on a test Mac. Review signing identities, hardened runtime entitlements, nested code signing, notarization, stapling, Gatekeeper, installation and updates separately. The local packager performs none of these release steps.
