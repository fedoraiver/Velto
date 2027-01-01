# 清理录音时可能误删替换文件

[English](34bda28c-02c5-4568-a055-573c12890903-recording-cleanup-replacement.md) | 中文

## 症状与根因

身份检查完成后，一次晚到的重命名可能使另一文件占用暂存文件名。保存成功后的显式清理和[写入器](../../engine/src/session/audio_recording/writer.rs)释放时的自动删除都会移除当时占用该名称的文件。

## 修正

禁用按路径自动清理。保存、丢弃和释放写入器时使用[同一套清理逻辑](../../engine/src/session/audio_recording/cleanup.rs)。Windows x64 通过原句柄取得带删除权限的新句柄，禁止继续共享删除权限，复核文件名后按句柄请求删除。macOS 和 Linux 将目录项以排他方式移入新建的私有目录，删除前对照已打开的文件检查设备号、inode 和链接数。若身份不符，尝试在不覆盖其他文件的前提下移回原位。原名再次被占用时，保留两个目录项并报告隔离位置。绝不递归删除该目录。

清理失败不会回滚已成功的保存。显式丢弃仍会结束本次录音。发布失败的处理另见[核实录音恢复建议](17565fe8-7d09-46c6-8bf4-50bc80560347-unverified-take-recovery.zh.md)。

## 验证与边界

在 macOS arm64 上，`cleanup_removes_only_the_open_recording_after_a_late_rename` 和 `failed_restore_preserves_both_late_arrivals_without_recursive_cleanup` 使用临时空文件和句柄身份检查通过验证。写入器替换测试和[工程包保存与丢弃测试](../../engine/src/session/audio_recording/package_tests.rs)也已通过。本次未验证 Windows 和 Linux。Unix 上的检查以私有目录始终由引擎控制为前提，无法保证在该目录内部存在并发写入者时原子地完成比对和删除。
