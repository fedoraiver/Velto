# Velto 能把音频送进 FL Studio 原生效果器再传回来吗？

[English](fl-external-fx.md) | 中文

**FL Studio VSTi Multi 无法在 Velto 中直接用作音频插入效果器。**通过两条本机连接，或许可以将一路立体声送进独立运行的 FL Studio 再传回 Velto。本方案将这种回送作为可选的外部效果。Velto 目前没有内置的 FL 回送管理功能。本评估仅依据文档和源代码。插件兼容性、隔离效果、时序、实际声音和导出均未验证。

## 音频能从哪里进入

根据 [Image-Line 插件手册](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm)，宿主可以发送 MIDI 控制消息、同步播放状态和速度，FL Studio 则向宿主提供最多 16 路立体声输出。Multi 没有文档所列的通用宿主音频输入。官方接口不支持通过这些输出端口把 Velto 片段、乐器输出或总线信号送进 FL 效果器。[混音器的外部输入](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm)来自音频设备。分配混音器输出不会增加输入。

[Velto 的 Windows x64 宿主](plugin-host.zh.md)可以直接加载兼容的 VST2 DLL。[Multi 配置](fl-studio.zh.md)要求使用没有音频输入的 MIDI 乐器。其他 VST2 设备可能提供音频输入，包括侧链。接线要求目标实例实际提供相应的输入引脚。Velto 的[共享乐器声部](../engine/src/edit/parts.rs)将 MIDI 轨道与乐器输出关联起来。为声部填写混音器插入轨编号不会创建音频输入。

## 立体声插入效果候选方案

[Blue Cat's Connector](https://www.bluecataudio.com/Products/Product_Connector/) 提供 Windows x64 版 VST3 插件。[FL Studio 支持 VST3 效果器](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins_supported.htm)。[Connector 手册](https://www.bluecataudio.com/Doc/Product_Connector/)介绍了远程处理方案，在发起端插入一个双向实例，在负责处理的应用中使用两个实例。初步设计让三个实例都在同一台电脑上运行。下表中的 A 和 B 代表两个不同的 `LOCAL HOST` 端口。

| 阶段 | 建议的信号路径 |
| --- | --- |
| Velto 插入点之前 | 将音源信号经过前置 Velto 效果器送到 Connector，由它在 A 上发送（SEND）。同一实例在 B 上接收。 |
| 独立运行的 FL Studio | 在专用混音器轨道上，先用 Connector 在 A 上接收（RCV），再按插槽顺序通过 FL 原生效果器，最后用 Connector 在 B 上发送（SEND）。断开其他输入、发送和通往主轨的路由。 |
| Velto 插入点之后 | 将 Connector 在 B 上接收（RCV）的信号依次送入后置 Velto 效果器、推子和混音。关闭 `Thru` 直通，只监听一次返回信号。 |

FL 从上到下处理[效果器插槽](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_plugin.htm)。发送端在轨道推子之前取出处理结果。没有常规输入且未连接主轨时，FL 能否持续处理这条独立的效果链仍需验证。若要并联混响，在 Velto 中保留一条干声通路，把外部效果插在独立的返回轨上，并将混响设为全湿。禁止把返回轨再送回 A。

如果已安装的 Multi 版本能直接托管，还可以保留 A，把接收端和原生效果器放进该 FL 实例，改用一路专用的 Multi 输出回传，省去 B。这要求宿主明确按发送轨、乐器、返回轨的顺序调度。普通乐器处理图可能先处理 FL，后处理发送端，导致多出一个块的延迟或丢失数据。在宿主能力和处理顺序均得到验证前，暂缓采用此方案。

在 Windows 上，FL 一端还可以考虑 Connector ASIO 驱动。它依赖 Connector 发来的数据流，并会改变 FL 的设备选择。[VB-CABLE A 和 B](https://vb-audio.com/Cable/) 则提供两台独立的虚拟设备，可分别用于发送和回传。这两种备选方案都需要核查驱动和路由。[Velto 输入监听](devices.zh.md)即使在停止播放时也能把输入经轨道送入主输出。若再将主输出送入 FL，就会形成反馈环路。设计中应排除系统混音捕获、修改默认设备和自动开启监听。

## 私有回送需要满足的条件

- **端点。** 音源、目标和两个传输方向都需用户在本机明确批准。关闭网络转发、MIDI 和时钟传输。Connector 接受最先连入监听端口的发送端。仅凭端口号无法验证对端身份。只有确认端口仅绑定本机回环地址，且对端属于获准的会话，才能认定回送是私有的。若无法保证这两点，Connector 仅供手动实验，另行评估仅允许已获准会话访问的专用桥接方案。
- **反馈与故障。** 将往返两段建模为一个有明确顺序的插入效果。拒绝从其输出绕回输入的任何路径，包括经过总线或主轨的间接发送。FL 内部的反馈检查无法看到完整路径。若返回信号缺失、迟到或来源有误，丢弃过期数据并报告故障。串联时回退到延迟对齐的干声，并联时将返回轨静音。音频回调绝不能阻塞。仅凭插件工作进程正常运行，Velto 无法判断外部连接是否已断开。
- **延迟。** 需计入双向传输、缓冲、FL 处理和 Velto 工作进程的延迟。在 48 kHz 下，每个[实时宿主组](../engine/src/plugins/host/shared.rs)上报的总延迟 `latency_frames` 已包含 512 帧的流水线延迟（约 10.67 毫秒）和插件的原生延迟。Connector 提供延迟估算值，并提示可能存在一个缓冲区的对齐误差。尽量统一采样率和块大小。计入已上报的延迟，避免重复补偿。时钟漂移、掉音和干湿声相位对齐均需单独验证。
- **许可与信任。** 用户需自行取得 [FL Studio](https://support.image-line.com/action/knowledgebase?ans=666)、在 FL 内使用的各个[原生效果器](https://support.image-line.com/action/knowledgebase?ans=504)以及 [Connector 的许可](https://bluecataudio.com/Legal/Terms/)。演示版限制实例数，并会周期性地旁通处理。不得打包分发二进制文件或凭据。已保存的项目不授予启动或连接权限。Velto 对本机工作进程的授权不涵盖 FL 会话及其中的插件。

## 离线导出结论

现阶段仅考虑实时回送。手册的远程处理示例提醒读者注意实时串流的限制。[Connector 1.5 新增可选的同步离线渲染模式](https://www.bluecataudio.com/Blog/tip-of-the-day/connector-adds-offline-bounce-render-and-freeze-support/)，适用于 Localhost 和 Network，默认关闭。对端缺失时，每个处理块都可能等待超时。与音频设备绑定的应用仍可能受实时速度限制，上报的延迟也可能改变。

Velto 的[离线工作进程](../engine/src/plugins/host/offline.rs)需要重新授权并使用已冻结的插件状态。Connector 快照无法冻结另一端的 FL 项目、路由或效果器尾音。将来若由 Velto 管理外部插入效果，在能够复现这些依赖之前，应在导出前拒绝依赖该回送的混音和分轨任务。当前的通用插件宿主无法自动识别这种依赖。若另行录得包含尾音的湿声，并验证录音和时间对齐情况，可在项目副本中用它替换实时通路。

## 后续非音频验证

1. 对照厂商资料和已有元数据，核查具体版本、总线布局、端口绑定、对端身份识别和许可。记录未知项。无法确认会话归属时，拒绝建立私有连接。
2. 用模拟路由描述检查串联和并联示例能否通过，同时拒绝端口复用、端点接反、重复干声通路和经过主轨的环路。确认打开项目或撤销编辑不会授予访问权限。
3. 仅用帧编号和模拟回复检查延迟计算、超时、跳转或重连后的过期回复，以及两种故障回退策略。确认回送不可用时会阻止依赖它的导出，且不影响无关分轨的导出资格。

以上检查无需安装软件、加载插件、启动 FL、访问设备、运行 DSP 或渲染。检查通过后，再单独决定是否进入运行时验证。
