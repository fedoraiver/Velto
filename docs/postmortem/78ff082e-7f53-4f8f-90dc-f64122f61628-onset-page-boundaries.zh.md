# 常驻内存的起音夹具可能漏掉跨存储块错误

[English](78ff082e-7f53-4f8f-90dc-f64122f61628-onset-page-boundaries.md) | 中文

## 覆盖缺口

[原测试](../../engine/src/audio/media/transients/tests.rs)跨过了 65,536 帧的查询页边界，但使用的是常驻内存数据。[快照读取器](../../engine/src/audio/media/storage.rs)允许读取跨块的常驻内存切片。分页存储的单次切片必须落在一个 8,192 帧的块内。因此，常驻内存测试通过仍可能漏掉跨两个块的非法读取。此次没有证据表明检测结果有误。

## 修正

[分页逻辑](../../engine/src/audio/media/transients.rs)将两个方向上的相邻窗口映射到升序的原生帧区间，按块边界拆分读取。上下文可以与下一次请求重叠。只有本页半开区间内的偏移才能产生标记。即使当前页为空，客户端也必须按续页偏移继续读取。

## 验证与边界

[纯索引遍历](../../engine/src/audio/media/transients/paging.rs)在 8、44.1 和 768 kHz 下的正反向检查均通过。裁剪起点放在存储块边界前一帧，覆盖单帧、整页倍数和不足一页的尾段。[假页面测试](../../ui/src/arrangement/transients/tests.rs)也已通过，覆盖分页边界两侧紧邻的标记和空白首页。两项检查均未打开快照，也未验证解码、起音筛选或播放。另一个坐标问题见[波形裁剪边界的舍入](672e04c2-db21-402a-98ed-a1074002f642-waveform-cut-roundoff.zh.md)。
