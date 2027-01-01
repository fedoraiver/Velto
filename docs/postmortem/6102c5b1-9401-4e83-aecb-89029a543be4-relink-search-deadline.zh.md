# 最后一次文件核验期间搜索可能过期

[English](6102c5b1-9401-4e83-aecb-89029a543be4-relink-search-deadline.md) | 中文

## 触发条件与原因

请求开始时的检查可能恰好赶在 120 秒期限之前通过，文件核验或暂存结束时却已过期。只在目录项之间检查取消信号，还可能迫使工作线程读完整个大文件。

## 修正

[目录搜索](../../engine/src/media/relink.rs)在同一文件句柄的两遍读取过程中检查取消和过期。[预览逻辑](../../engine/src/session/media/relink.rs)在组装完结果后再次核验标识，然后才返回结果。[发布逻辑](../../engine/src/session/media/relink/publication.rs)在暂存前和每次排他移动前复核。最终核验失败时，整批按相反顺序回滚。遇到竞争文件时必须同时保留该文件和备份。另见[资源安装中断](d9c1d90a-cb0f-4662-9971-09fdd830f51d-interrupted-package-install.zh.md)。

## 验证与限制

[过期和冲突测试](../../engine/src/session/media/relink/tests.rs)直接设置期限、取消工作线程，并在第一个链接移动后放入竞争文件。测试检查原始清单、两份外部占位文件、修订和历史。这些检查在 macOS arm64 上通过。未测量取消延迟，也未模拟进程崩溃。
