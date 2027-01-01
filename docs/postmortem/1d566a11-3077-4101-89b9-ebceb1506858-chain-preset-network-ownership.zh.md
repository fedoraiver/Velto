# 线性整链预设可能被追加到混音网络源轨

[English](1d566a11-3077-4101-89b9-ebceb1506858-chain-preset-network-ownership.md) | 中文

## 触发条件与原因

[混音网络](../mixer-network.zh.md)接管源轨的主输出后，源轨仍可带有普通插槽。原来的整链保存逻辑会拒绝网络轨道，预览和应用却只检查拟写入工程的路由和插槽布局。[网络校验](../../engine/src/edit/network.rs)有意允许源轨包含额外插槽。因此，跳过可选的输出映射后，网络可能仍然有效，但预设会被追加到整链功能不支持的轨道上。

## 修正

[整链编辑器](../../engine/src/edit/chain_presets.rs)在保存前和构造目标编辑前都检查轨道是否属于网络。网络源轨和生成轨均会被拒绝。预览会说明原因，不会签发确认值。应用时会在发布状态前重复同一检查。网络编辑器本身的规则保持不变。

## 核查与局限

[回归测试](../../engine/src/session/chain_presets/tests.rs) `network_source_and_generated_track_reject_both_save_and_append` 使用合成元数据，在 macOS arm64 上通过。对这两类轨道，被拒绝的请求均未改写工程文本、新增撤销历史、创建目标状态或增加预设库条目。原生设备和交互式网络编辑尚未验证。

相关案例 · [防止整链预设混入 ARA 归档](abb80566-ab7b-42dd-97eb-fa1ea7828cea-chain-preset-archive-ownership.zh.md)
