# 新工程和导出文件导致原包无法关闭

[English](d8c36840-99ae-40e1-a3de-59105f68a11c-package-relative-output.md) | 中文

## 症状与根因

相对输出路径以内部源码所在的目录为基准。即使新文件与工程无关，只要它不在已核验的工程包清单内，就会阻止保存和清理。

## 修正

使用[外层路径](../../engine/src/session/managed.rs)作为输出基准，也传给会话页。写入前核对显式路径。解析和查找工程资源仍用内部路径。

## 回归与边界

原先的测试是 `new_project_creates_a_velto_file_beside_the_package_with_explicit_grants`。从 `61fde755` 起，新建工程只允许使用工程包，[file_new_creates_only_packages_beside_the_current_package](../../ui/src/workbench/project_open.rs) 检查目标路径和明确授予的媒体访问权限。`package_session_guards_private_files_and_reopens_without_external_media` 检查写入边界。未进行真实导出渲染。
