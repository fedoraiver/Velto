# 插件查找或扫描期间关闭 Studio 会要求额外确认

[English](9f33b0fb-e019-45fb-8f0f-0423075d4a0c-plugin-catalog-exit.md) | 中文

## 现象与原因

在后台查找插件或扫描模块时关闭 Studio，即使工程没有待保存的修改，也可能看到 `Wait for plugin discovery or scanning to finish.`。[桌面端预检](../../engine/src/session/plugin_host.rs)和[引擎退出检查](../../engine/src/session/managed.rs)共用同一套[工作检查](../../engine/src/session/managed_desktop.rs)。只要插件列表仍在更新，检查就会返回 `work`，还没来得及检查实时音符或未保存的插件状态。

## 需求变更与保护措施

用户希望仅有插件查找或扫描在进行时，关闭 Studio 无需再次确认。任务仍由引擎负责。若两处都去掉这项检查，引擎可能在取得任务结果前就退出。

[关闭对话框](../../ui/src/titlebar/close.rs)仍会先处理未保存的修改。若还有其他参与者，引擎会跳过预检，让会话继续运行。否则，`check_plugin_exit` 会忽略插件查找和扫描，但仍会在检查插件状态之前报告录音等其他工作。

桌面端正常退出后，`managed_release_blocked` 仍会检查 `discovery.busy()`。即使没有新请求，[控制循环](../../engine/src/main.rs)也会轮询会话。[查找或扫描线程](../../engine/src/plugins/mod.rs)结束后，轮询会回收线程并清除忙碌标志，任务失败时也一样。引擎退出前会重新检查参与者、待处理工作、未保留的修改、工作副本和插件状态。通过 Manager 主动关闭会话、进入休眠或回收无桌面的空闲会话时，仍需等待查找或扫描结束。

另见[引擎如何识别最后一个客户端](2adf464d-293c-4943-a777-5d097607b91b-last-project-client.zh.md)和[空闲 MIDI 端口为何可以保持连接](f1fdc81c-857d-4de4-853d-19646595b725-idle-midi-exit.zh.md)。

## 验证与局限

静态复查 `74c91b45` 确认，桌面端预检可以通过，此时引擎仍需等待任务结束。[最后一个客户端退出测试](../../engine/src/session/managed/last_client_tests.rs)覆盖查找空目录、原生加载前因模块标识校验失败而终止的扫描、待发 MIDI 音符和第二个客户端。使用无声工作进程的用例还检查了查找结束后，插件状态已更改是否仍会阻止引擎退出。

查找、扫描失败和插件状态未保存的测试均在 Windows 上通过。补充用例覆盖任务完成时仍有客户端连接、模拟 MIDI 录音和未保留的独立修改。测试直接轮询工作线程，未运行完整控制循环、原生扫描进程或录音设备。
