# Windows 原样文件路径产生无效媒体引用

[English](e55ae642-7255-46e3-b945-ea93dfdc2bc5-picked-media-disk-prefix.md) | 中文

计算相对路径时只有工程路径去除了原样盘符前缀，所选文件可能变成类似网络路径的无效媒体引用。现在只按已识别的本地盘符计算双方的逻辑路径，保留原始选择，对不支持的命名空间或数据流显示警告。

[`media.rs`](../../ui/src/media.rs) · [`tests.rs`](../../ui/src/media/tests.rs)

Mac 外部文件和包内成员样例通过。`picked_verbatim_disk_files_keep_identity_and_reject_non_disk_prefixes` 已列入 Windows 清单，仍待在 Windows 上执行。

另见[去除授权目录名末尾的空格会指向其他目录](515a6f53-6724-429d-aa16-bed44ed90d28-media-grant-spelling.zh.md)。
