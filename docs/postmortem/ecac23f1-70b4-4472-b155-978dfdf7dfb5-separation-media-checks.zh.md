# 分离音轨应使用当前的片段处理路径

[English](ecac23f1-70b4-4472-b155-978dfdf7dfb5-separation-media-checks.md) | 中文

## 触发条件与根因

将[音轨分离](../separation.zh.md)和变调、伸缩、Warp 支持首次合并编译测试时，Rust 报错 `E0432`。[交接输入](../../engine/src/audio/separation.rs)仍在导入 `Requirements`。原先它用于拒绝旧播放路径无法处理的编辑。[片段处理器](../../engine/src/audio/media/process.rs)已经支持这些编辑，媒体模块也已移除旧检查。

## 修正

删除失效的导入和调用。输入仍须匹配当前加载代次、指纹与媒体声明，帧范围也必须符合限制。静音区域和带有任何 ARA 绑定的区域仍禁止交接。制作副本时，与其他媒体操作共用同一个片段处理器。

## 验证与限制

引擎、界面和协议在 macOS arm64 上通过了锁定依赖的离线编译。[元数据回归用例](../../engine/src/audio/separation.rs) `separation_edited_clip_requires_the_current_source_before_copy` 使用空采样缓冲区，验证了所选帧范围和保留的编辑，也确认了代次或指纹改变、片段静音后会拒绝交接。该用例和[放置实例用例](../../engine/src/session/media/separation/tests.rs) `separation_uses_current_placements_and_reserves_retained_origins` 均通过。冻结和非当前版本的实例会保留各自的 ID，不能选作导入目标。

检查止于制作副本之前。未解码输入、测量声音、渲染文件、运行 UVR6 或打开窗口。
