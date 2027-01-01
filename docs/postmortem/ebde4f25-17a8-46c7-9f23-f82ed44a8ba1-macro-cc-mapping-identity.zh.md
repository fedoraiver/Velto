# 更换离线 CC 映射表可能改变已保存宏的写入结果

[English](ebde4f25-17a8-46c7-9f23-f82ed44a8ba1-macro-cc-mapping-identity.md) | 中文

## 触发条件与原因

把宏绑定到 CC 11，保持实例、适配器注册信息和读写端点不变，将已批准的映射表换成一张对调了索引 126 和 127 对应值的表。原来的[宏绑定](../../engine/src/session/parameter_macros.rs)只标识了端点，遗漏了映射表。旧宏请求写入 127 时，实际可能存入 126。新表又会把 126 解码为 127，因此只验证回读值无法发现变化。

## 修复

计算 `macro_binding_id` 时，按顺序纳入全部 128 个表项的摘要。[离线适配器](../../engine/src/session/plugin_history/parameters/runtime.rs)向这项计算提供映射表，公开的 `write_source` 字段保持不变。绑定身份和权限分别校验。发布前复核当前写入路径和分离暂存的替换实例，每次尝试替换工程文件时都要复核。所有受影响的实例均验证通过后，才能存储第一份新快照。

绑定变化后，核对新路径并[重新绑定目标](../parameter-macros.zh.md)。宿主重启时，地址中的代次可能变化。只有独立授权仍然有效且持久身份一致时，才可以重新解析已保存的引用。新绑定必须指定当前代次。

## 验证与边界

[CC 换表测试](../../engine/src/session/plugin_history/parameters/runtime/parameter_macros.rs)在注册信息和端点相同的条件下比较两张表，检查直接写入、预览、事务、修改映射、撤销栈、重做栈和重新绑定后的实际字节。[多实例测试](../../engine/src/session/parameter_macros/tests.rs)分别模拟拒绝访问、暂存实例的路径变化、写入失败和回读值错误。夹具只使用合成状态，不运行厂商代码。

CC 换表和多实例检查均在 macOS arm64 上通过，使用临时工程，未打开用户设置。本轮未验证原生宿主、实体 MIDI 设备和 Windows。
