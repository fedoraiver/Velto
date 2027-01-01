# Windows 原样文件路径产生无效媒体引用

[English](e55ae642-7255-46e3-b945-ea93dfdc2bc5-picked-media-disk-prefix.md) | 中文

计算相对路径时只有工程路径去除了原样盘符前缀，所选文件可能变成类似网络路径的无效媒体引用。现在只按已识别的本地盘符计算双方的逻辑路径，保留原始选择，对不支持的命名空间或数据流显示警告。

[`media.rs`](../../ui/src/media.rs) · [`tests.rs`](../../ui/src/media/tests.rs)

最初的 Mac 测试通过，覆盖外部文件和包内成员。在 `55451fdd` 上，`picked_verbatim_disk_files_keep_identity_and_reject_non_disk_prefixes` 已在 Windows x64 上通过。测试核对了相对路径和未改动的原始选择，并确认会拒绝 UNC 路径、设备路径、卷路径和备用数据流。测试只用路径字符串，未打开原生文件选择器。

另见[去除授权目录名末尾的空格会指向其他目录](515a6f53-6724-429d-aa16-bed44ed90d28-media-grant-spelling.zh.md)。
