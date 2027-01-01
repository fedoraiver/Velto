# Windows 重链测试把设备路径写入了媒体清单

[English](2e0024d9-ebfe-4cf9-b8b1-25ffb3f3cda7-relink-manifest-paths.md) | 中文

## 触发条件与原因

在 `5b03d307` 上，`batch_relink_protects_inactive_ara_aliases_and_expires_on_version_switch` 在 macOS 上通过。在 Windows 上，测试还没来得及检查非当前版本的片段，`relink_inputs` 就拒绝了测试数据，报错 `Invalid .velto-links.json media manifest.`。

[重链测试](../../engine/src/session/media/relink/tests.rs)将临时目录转换为规范路径。Windows 会在这一步添加逐字路径前缀。两处测试直接把这样的路径写进了 `File.source`。[清单校验代码](../../engine/src/package/links.rs)调用的 [validate_path](../../engine/src/media.rs) 会拒绝设备前缀。[收集素材的代码](../../engine/src/session/collect.rs)在写入清单前已经会转换规范路径。

## 修正与检查

共享链接和文件冲突两处测试都改用 [absolute_name](../../engine/src/session/collect/links.rs)。写入共享链接的清单前先校验内容。保留原有缩进，确保撤销时仍须逐字节恢复原文。

在 `55451fdd` 上，四项专项测试均在 Windows x64 和 macOS arm64 上通过。上述非当前版本别名测试和 `batch_relink_protects_all_aliases_of_an_ara_bound_link` 确认，即使 ARA 绑定属于非当前版本，也能保护两个别名。切换版本后，旧预览失效。`batch_relink_link_pins_and_present_original_cannot_be_overridden` 检查了锁定的内容和预期路径上的原文件。在 `batch_relink_second_link_collision_rolls_back_the_entire_batch` 中，第二个链接发生冲突后，系统回滚了第一个链接，并保留了其他操作写入的文件。这些检查使用临时目录和标记字节，不涉及真实 ARA 插件或播放。另见[重链历史中的轨道版本选区](f9a8e406-256e-4e07-a44d-d1d43312cadf-relink-version-focus.zh.md)。
