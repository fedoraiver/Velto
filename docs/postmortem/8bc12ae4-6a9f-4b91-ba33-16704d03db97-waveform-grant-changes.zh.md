# 桌面权限变化后仍沿用波形缓存

[English](8bc12ae4-6a9f-4b91-ba33-16704d03db97-waveform-grant-changes.md) | 中文

## 症状与根因

移除桌面端的全项目 `files` 权限后，新的峰值请求会被拒绝，旧波形仍可能显示。恢复权限后，缓存中也可能仍保留先前的错误。这两种操作都不会改变[桌面缓存](../../ui/src/arrangement/waveforms.rs)使用的项目修订号和已准备素材的代次。

## 修正

[托管会话快照](../../engine/src/session/managed.rs)在桌面端缺少[全项目文件权限](../../engine/src/session/participants/local.rs)时将 `media_generation` 置为空值。桌面端在下一次同步时丢弃峰值和待处理的读取请求。恢复权限后，快照重新提供当前代次。已绑定的远程客户端仍收到经过筛选的快照。每次读取峰值仍会检查当前权限。

## 验证与边界

权限和快照条件的隔离模拟通过，覆盖权限移除、限定轨道、恢复权限、连接被替换和远程参与者。[缓存测试](../../ui/src/arrangement/waveforms/tests.rs)使用模拟峰值运行通过。托管快照模块新增的模拟套接字测试 `waveform_generation_tracks_desktop_file_access_without_an_edit` 在审查时仍待集成验证。权限变化会在下一份快照到达时反映到显示中。

另见[编排中的音频片段显示为空白](4af5fb3e-32d3-460e-9a7c-8d2fdd714b99-blank-clip-waveforms.zh.md)。
