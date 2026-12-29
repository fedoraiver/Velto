# Windows 拒绝移动已验证的暂存目录

[English](4b64e7c6-f7f2-4a43-a92c-3b36f9020108-staged-deployment-lock.md) | 中文

## 症状与复现

三个程序都通过了 `--build-info` 检查，随后 Windows 拒绝将 `.velto-stage-*` 移到 `target/use`。回滚恢复了旧副本，再次发布同一构建时成功。复现时以不共享删除权限的方式打开一个暂存程序文件，在换版期间保持只读句柄。

## 原因与修复

文件校验完成时仍可能有其他句柄阻止目录改名。首次故障的占用者未查明。确认运行副本可以独占访问后，只对暂存目录移动时出现的 Windows 错误 5、32 或 33 重试。依次等待 40、80、160、320 和 640 毫秒，每次重试前复核清单与文件哈希。目标目录重新出现时停止重试。失败时恢复旧副本，若恢复也失败则报告备份路径。

## 验证与边界

临时读句柄在 Windows PowerShell 5.1 和 PowerShell 7 上均复现了故障。修复后，短暂占用解除即可发布，持续占用时回滚到可用的旧副本。用例也检查了运行副本被占用时拒绝换版。持续占用可能妨碍临时文件清理。不得关闭用户进程来强行换版。

核对位置 · [Velto-Deploy.ps1](../../tools/Velto-Deploy.ps1) · [test_deploy.py](../../tools/test_deploy.py) · `f043f0a`

相关案例 · [构建成功后仍看不到新控件](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.zh.md)
