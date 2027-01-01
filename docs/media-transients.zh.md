# 检查媒体片段的起音

[English](media-transients.md) | 中文

用起音标记查找已准备素材中的起音并移动播放头。检测使用会话副本中尚未应用增益、淡化、ARA 处理或其他效果的源数据。它不会载入原文件、启动播放或分割片段。

## 在编排中检查位置

1. [准备源素材](guide.zh.md)，打开媒体片段的快捷菜单，选择**检测起音…**。受管桌面端需要工程全局的 `files` 权限。
2. 以 dBFS 为单位调整**起音阈值**。首次预览默认使用 −24 dBFS。调低阈值可以纳入较弱的起音。桌面端在本地筛选已有结果。
3. 收齐所有页面后，点击时间即可排除或恢复该位置。时间以片段起点为零，单位为秒。悬停可查看工程拍位置、源帧和峰值。片段起始边界的起音可以出现在预览中，但不能作为候选切片位置。
4. 选择**接受候选位置**，在本地保留选中的候选点。点击已接受的时间会发送 `seek`。在托管桌面端，跳转还需要全项目的 `transport` 权限。选择**清空**可移除标记。以上操作均不会增加工程撤销记录。

**取消**会停止请求后续页面，并在上次接受的标记仍有效时恢复显示。如果页面被拒绝、工程修订号或素材代次变化、权限失效或连接断开，桌面端会清空结果。恢复访问后请重新检测。每个片段在筛选前最多可预览 16,384 个标记。超出限制时请改用较短的片段。

## 理解源位置

标记会计入裁剪范围、静态反向设置、拉伸比例、Warp 锚点和工程速度图。片段有反向自动化轨道时，预览和接受后都会持续显示提示。即使播放方向随自动化变化，**标记和跳转仍按静态方向定位**。例如，对一个长一秒的正向片段，即便自动化令全段反向播放，源起点后 0.25 秒的帧边界仍会映射到片段内的 0.25 秒处。处理后的声音在该位置可能不同。

## 从客户端分页读取

从同一次 `get` 或 `sync` 响应中获取 `revision` 和非空的 `media_generation`。用 `clips` 查询取得片段实例 UID。下例以 −24 dBFS 为阈值请求第一页。

```json
{"op":"read_media_transients","revision":7,"media_generation":3,"clip_uid":"keys:intro","threshold_dbfs":-24,"offset_frames":0}
```

- 保持两个版本值、`clip_uid` 和 `threshold_dbfs` 不变。阈值范围为 −72 至 0 dBFS。即使 `markers` 为空，也要将非空的 `next_offset_frames` 作为下一页的 `offset_frames`。遇到 `null` 即结束，也可停止请求后续页面以取消。每页最多覆盖 65,536 个原生帧，采样率较低时页长可能更短。
- 每页负责 `[offset_frames, end_offset_frames)`，从片段的静态方向起点计数。源区间 `[source_start_frame, source_end_frame)` 始终按升序表示。反向时首个样本的索引为 `source_end_frame - 1`，起始边界为 `source_end_frame`。
- 每个标记包含绝对帧边界 `source_frame`、对应的源时间 `source_seconds`、映射后的片段时间 `local_seconds` 和从零开始的工程拍位置 `beat`、起音峰值 `peak_dbfs` 及候选切片提示 `slice_candidate`。按拍位置跳转前，先检查这一页的 `reverse_automation_ignored`。
- 遇到 `conflict`，请丢弃全部页面并刷新两个版本值。素材未准备、片段无效、偏移到达或超出末端都会导致请求失败。请勿拼接源 ID、指纹或分页序列不同的结果。

受信任的 Python 操作调用 `ctx.read_media_transients(clip_uid, threshold_dbfs, media_generation=ctx.media_generation, offset_frames=0)` 需要 `project.read`、`media.read` 和 `files.read`。将 `velto.read_media_transients` 加入操作队列还需要 `actions.invoke`。请在非预览模式下单独执行该操作，不要与编辑或其他操作混用。任务完成后，从它的 `media` 字段读取页面。查询不会授予文件访问权限。
