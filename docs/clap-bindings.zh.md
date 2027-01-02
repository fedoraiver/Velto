# 重新生成 CLAP 绑定

[English](clap-bindings.md) | 中文

[扫描器](../engine/src/plugins/clap.rs)、[隔离工作进程](../engine/src/plugins/host/clap/mod.rs)和[扫描测试夹具](../engine/src/plugins/fixtures/clap.rs)共用[仓库中的 Rust 绑定](../engine/src/plugins/clap_ffi/generated.rs)。Windows x64 和 macOS arm64 的常规构建离线读取这个文件。CLAP 不增加 Cargo 依赖或构建脚本，无需安装 SDK 或联网。运行时行为见[插件托管](plugin-host.zh.md)。

## 来源和许可

[入口头文件](../tools/clap/wrapper.h)引入 Velto 使用的稳定接口。[23 个头文件](../tools/clap/include/clap/)均原样取自 [free-audio/clap 1.2.11](https://github.com/free-audio/clap/tree/e0657772aac32bb40ab383d9bc2e342ee77aab6a/include/clap)，对应提交 `e0657772aac32bb40ab383d9bc2e342ee77aab6a`。复制头文件和绑定时请保留 [MIT 许可声明](../tools/clap/LICENSE)。

[生成脚本](../tools/generate_clap.py)先读取 `LICENSE`，再按路径顺序读取各头文件，校验整体的 SHA-256 摘要。每一项依次包含相对于 `tools/clap/` 的路径（使用正斜杠）、一个零字节、原始文件字节和另一个零字节。升级 SDK 时，先核实上游标签和提交，复制所需文件和许可证，再复核摘要和版本断言，最后重新生成绑定。

## 生成和校验

只有重新生成或比对绑定的维护者才需要 Python 3.10 及以上版本、bindgen-cli 0.72.1、libclang、rustc 和 rustfmt。本次使用 LLVM 22.1.8 和 Rust 1.100.1。如果搜索路径中没有 libclang，请在当前终端将 `LIBCLANG_PATH` 设为它所在的目录。在仓库根目录安装一次生成工具，然后运行校验。

```sh
cargo install bindgen-cli --version 0.72.1 --locked --root target/clap-bindgen
python tools/generate_clap.py --check --bindgen target/clap-bindgen/bin/bindgen
```

Windows 上请使用 `target/clap-bindgen/bin/bindgen.exe`。如果 `PATH` 中已有指定版本，可以省略 `--bindgen`。将 `--check` 改为 `--write` 即可重新生成。审阅差异后再次运行 `--check`。文件过期会导致校验失败，校验不会覆盖文件。

两种命令都会分别按 Windows x64 和 macOS arm64 解析 C 头文件。脚本保留 C 枚举常量在两个目标上的符号差异，遇到其他差异则报错。随后，它在本机目标上通过 `rustc --emit=metadata` 检查[布局和事件头](../engine/src/plugins/clap_ffi/mod.rs)以及[回调类型](../tools/clap/check.rs)。这些检查不会链接或运行插件。集成验证仍需在两个平台上分别进行原生构建。
