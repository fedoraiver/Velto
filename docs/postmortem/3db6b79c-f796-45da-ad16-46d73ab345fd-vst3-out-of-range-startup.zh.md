# 一个越界的 VST3 启动值导致整个控制器无法启动

[English](3db6b79c-f796-45da-ad16-46d73ab345fd-vst3-out-of-range-startup.md) | 中文

## 证据与原因

在 `a1cf89c4` 上，FM8 通过了总线协商，随后报出 `stage=create`、`reason=parameter_metadata`，标志位为零。[桥接层](../../engine/src/plugins/host/native/bridge.cpp)报告了 1,103 行参数。索引 26 对应 ParamID 25，`getParamNormalized` 返回 `-0.010101010091602802`，声明的默认值为零。[运行时校验](../../engine/src/plugins/host/native/status.rs)因此拒绝了整个控制器。若代入默认值或将读数限制到边界，[自动化](../../engine/src/plugins/host/schedule.rs)会在曲线结束时写回一个未经证实的值。

## 修复

工作进程保留全部 ID、原生索引、步数和能力标志。若启动读数有限但超出 [0, 1]，对外发布参数时略去该行，并在此实例的整个生命周期内拒绝对它执行[映射读取和暂存编辑](../../engine/src/plugins/host/native.rs)。后来的读数无法证明原来的启动值。非有限读数、保留或重复 ID，以及已发布参数新出现的越界读数仍会导致校验失败。

收到名称或数值变更通知时，先按 ID 逐行核验，再替换索引映射。若控制器有未发布的行，恢复状态后即使没有通知也要执行这项核验。[检查点验证](../../engine/src/plugins/host/worker.rs)仍要求状态回读完全一致。桥接层仍会在独立实例上验证已通知编辑的最终值。

## 验证与局限

实测值未通过原范围检查。用实测行数和异常行构造的合成参数表有 1,102 行启动值有效。[回归测试](../../engine/src/plugins/host/native/status_tests.rs)覆盖上下界外的读数、非有限读数、重排、后续读数恢复正常、能力变化、恢复失败和拒绝映射访问。相关 Rust 格式与空白检查通过。

在 Windows 上验证 `615610bf` 时，案例 `0035` 按确切的 VST3 类 ID 启动了 FM8。MCP 返回 1,102 行参数，末行 ParamID 为 `1835623536`，列表中没有 ParamID `25`。延后复核时宿主仍在运行。随后 FM8 成功停止并移除。

在 macOS 上验证同一提交时，工作区离线构建和引擎编译均成功。选取的 21 项测试全部通过，其中包括 11 项 `vst3_status_` 测试和 4 项 [`scoped_status_` 测试](../../engine/src/plugins/host/ipc/tests.rs)。此次未在 macOS 上验证原生桥接或实际插件。FM8 的声音输出和实机保存、还原流程仍未验证。

相关案例 · [参数较多的 VST3 控制器在读取首个参数前启动失败](685fef95-5991-4c2a-9460-a3e2d08f5a5c-large-vst3-controllers.zh.md)
