# Regenerate the CLAP bindings

English | [中文](clap-bindings.zh.md)

The [scanner](../engine/src/plugins/clap.rs), [isolated worker](../engine/src/plugins/host/clap/mod.rs) and [scanner fixture](../engine/src/plugins/fixtures/clap.rs) share the [checked-in Rust bindings](../engine/src/plugins/clap_ffi/generated.rs). Normal Windows x64 and macOS arm64 builds use this file offline. CLAP adds no Cargo dependency, build script, SDK installation or network step. See [plug-in hosting](plugin-host.md) for runtime behavior.

## Source and license

The [wrapper](../tools/clap/wrapper.h) includes the stable interfaces Velto uses. The [23 headers](../tools/clap/include/clap/) are an unmodified subset of [free-audio/clap 1.2.11](https://github.com/free-audio/clap/tree/e0657772aac32bb40ab383d9bc2e342ee77aab6a/include/clap) at commit `e0657772aac32bb40ab383d9bc2e342ee77aab6a`. Keep the [MIT notice](../tools/clap/LICENSE) with copies of the headers and bindings.

The [generator](../tools/generate_clap.py) verifies a SHA-256 digest over `LICENSE` followed by the headers in path order. Each entry includes its path relative to `tools/clap/` with forward slashes, a zero byte, the original bytes and another zero byte. To update the SDK, verify the tag and commit upstream, copy the required files and license, then review the digest and version guards before regenerating.

## Generate and check

Only maintainers regenerating or comparing the bindings need Python 3.10+, bindgen-cli 0.72.1, libclang, rustc and rustfmt. The reference run used LLVM 22.1.8 and Rust 1.100.1. If libclang is outside the search path, set `LIBCLANG_PATH` to its directory for the current shell. From the repository root, install the generator once and run the check.

```sh
cargo install bindgen-cli --version 0.72.1 --locked --root target/clap-bindgen
python tools/generate_clap.py --check --bindgen target/clap-bindgen/bin/bindgen
```

On Windows, use `target/clap-bindgen/bin/bindgen.exe`. Omit `--bindgen` if the exact version is on `PATH`. Use `--write` in place of `--check` to regenerate. Review the diff and run `--check` again. A stale file fails the check without being overwritten.

Both commands parse the C headers for Windows x64 and macOS arm64. The generator preserves the target-specific signedness of C enum constants and rejects any other difference. It then uses `rustc --emit=metadata` on the local target to check [layouts and event headers](../engine/src/plugins/clap_ffi/mod.rs) and [callback types](../tools/clap/check.rs). These checks neither link nor run a plug-in. A native build on each platform is still needed to verify integration.
