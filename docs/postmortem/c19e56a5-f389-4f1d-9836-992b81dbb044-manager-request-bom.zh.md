# 字节顺序标记导致首个 Manager 请求失败

[English](c19e56a5-f389-4f1d-9836-992b81dbb044-manager-request-bom.md) | 中文

## 现象与原因

在 Windows PowerShell 5.1 中，.NET Framework 的标准输入写入器可能在进程启动期间就写入控制台编码的前导字节。即使调用方直接写入 UTF-8 字节，第一个 JSON 对象前面仍可能多出两个字节。

## 修复

[进程辅助函数](../../tools/Velto-Build.ps1)在启动子进程之前选用无前导字节的编码。旧运行时在尝试启动后立即恢复调用方的控制台编码。请求按一行 UTF-8 写入，同时读取两个输出流，并拒绝多余回复。

## 验证与边界

[图形程序管道夹具](../../tools/test_deploy.py)分别在 Windows PowerShell 和 PowerShell 7 中用 `pythonw.exe` 运行临时脚本，检查非 ASCII 路径、编码恢复、长诊断和重复回复。两种环境均已通过。该测试隔离验证管道通信，未启动真实工程会话。
