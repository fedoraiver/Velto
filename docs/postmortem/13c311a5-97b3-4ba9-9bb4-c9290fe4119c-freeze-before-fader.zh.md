# 写入推子后的混音会重复应用轨道增益

[English](13c311a5-97b3-4ba9-9bb4-c9290fe4119c-freeze-before-fader.md) | 中文

## 触发条件与根因

[带插件轨道的冻结](../hosted-freeze.zh.md)会保留轨道混音控制。如果取普通导出的输出，增益和声像会写入文件，播放时又会应用一次。主输出限幅还会在轨道推子衰减信号之前削掉浮点余量。把快照中的自动化改为中性值也可能改变关联参数或侧链。

## 修正

[隔离目标轨道](../../engine/src/media.rs)及其必要的侧链输入。接入离线计划后，[WAV 工作线程](../../engine/src/audio/wav.rs)要求[音频图](../../engine/src/audio/graph.rs)选出唯一的主输出。只有这条连接读取插入链之后、推子之前的缓冲区。冻结跳过主输出增益、节拍器和限幅。侧链取样位置和自动化数值的含义保持不变。普通导出仍保留主输出处理。

## 验证与边界

已静态追踪 `Graph::prepare_freeze`、`Channel::route`、`Master::render` 和 [32 位浮点写入逻辑](../../engine/src/audio/export_format.rs)中的输出选择。[路由夹具](../../engine/src/exports/freeze_tests.rs)覆盖目标轨不在首位、控制联动以及上游侧链输入。音频图测试 `hosted_freeze_taps_only_the_isolated_output_before_mix_and_limiting` 在此仅作编译检查。未测量信号、浮点余量、动态延迟或可听尾音。

路由夹具在 macOS arm64 上仅使用工程元数据通过。测试未渲染文件。

相关案例 · [启用的插件导致冻结无法提交](c2e0d433-27bd-4349-a9a8-f6bf9af28c3b-hosted-freeze-bypass.zh.md)

## 电平采集后的限幅

静查 `d1f6d29f` 时发现，将限幅移到[电平采集](../../engine/src/audio/graph/levels.rs)之后，也使它脱离了 `Master::render` 中的冻结保护。数值为 1.25 的冻结采样到达浮点写入端时会变为 1.0。播放时再调低轨道增益也无法恢复这一差值。

从 `9c81c224` 起，[`Graph::finish_output`](../../engine/src/audio/graph.rs) 先采集电平，冻结时跳过限幅。普通预览和导出仍对两个声道限幅。总线输出仍在这一步之前读取推子后的缓冲区。

`hosted_freeze_taps_only_the_isolated_output_before_mix_and_limiting` 现已覆盖两条路径上的正负峰值。[`levels_first_overload_survives_control_and_callback_priming`](../../engine/src/audio/graph/levels/tests.rs) 检查输出限幅到 1.0 时电平表仍记录 1.25。macOS 集成检查对这两项仅编译并核对测试名。信号处理及实际渲染出的冻结文件内容仍待验证。
