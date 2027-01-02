# 参数较多的 VST3 控制器在读取首个参数前启动失败

[English](685fef95-5991-4c2a-9460-a3e2d08f5a5c-large-vst3-controllers.md) | 中文

## 证据与原因

在 `a1cf89c4` 上，Battery 4 和 Curve 2 已完成总线协商，但返回了 `stage=create`、`reason=parameter_metadata`，标志位为零，没有运行中的宿主。临时探针观察了[桥接层](../../engine/src/plugins/host/native/bridge.cpp)已有的参数计数调用。Battery 4 和 Kontakt 8 分别报告了 4,145 个参数，Curve 2 报告了 4,814 个。[绑定层](../../engine/src/plugins/host/native.rs)在读取任何名称或数值前就因数量超过 4,096 而拒绝了这些设备。[运行时](../../engine/src/plugins/host/native/status.rs)和[引擎](../../engine/src/plugins/host/ipc.rs)也各自检查了同一上限。

## 修复

三处 VST3 检查共用 8,192 行上限。逐项验证所有 ID，保留映射编辑使用的原生索引。管道两端根据启动请求中的设备确定回复上限。含 VST3 的组每次回复最多可发送 8 MiB，名称刷新也受此限制。名称最多有 128 个 UTF-16 码元，每个码元在 JSON 中最多占六个字节。编码时一旦超限就停止，整帧都不会写入管道。读取端先检查长度再分配内存。请求和其他组的回复仍限 1 MiB。VST2 和 CLAP 仍限 4,096 行。

## 验证与局限

用新旧上限分别核对实测数量，复现了三次因参数过多导致的拒绝，三个数量均在新上限内。合成的 JSON 数组包含 8,192 行，采用较长的数字字段和全部转义的名称，共占 7,315,457 字节。相关 Rust 格式与空白检查通过。

[控制器回归测试](../../engine/src/plugins/host/native/status_tests.rs)覆盖实测数量、上限、重排、超限和表尾的无效 ID。[管道回归测试](../../engine/src/plugins/host/ipc/tests.rs)覆盖完整参数表、名称刷新、各格式上限和超限帧拒绝。编译、测试执行和实际模块重新启动仍待集成验证。原有数量上限使探针无法检查这些控制器的各行参数。

相关案例 · [一个越界的 VST3 启动值导致整个控制器无法启动](3db6b79c-f796-45da-ad16-46d73ab345fd-vst3-out-of-range-startup.zh.md)
