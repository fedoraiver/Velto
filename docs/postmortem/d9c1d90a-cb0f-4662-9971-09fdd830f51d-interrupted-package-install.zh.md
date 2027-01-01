# 安装资源时中断导致已保存的工程包无法重新打开

[English](d9c1d90a-cb0f-4662-9971-09fdd830f51d-interrupted-package-install.md) | 中文

## 触发条件与表现

新资源已写入工作树，但清单或工程文本还没引用它，此时发布中断。等待工程头切换的第二份资源索引也可能引发同样的问题。外层工程包仍能通过校验，旧工作区却多出了文件。在清单核对范围内写临时文件时中断，也可能导致工程无法打开。

## 原因与修复

[发布流程](../../engine/src/package_workspace/draft/publish.rs)先安装依赖，再写元数据。如果发布失败时引擎仍在运行，就可以利用备份回滚。进程中断后，原来的读取逻辑无法区分已安装但尚未引用的成员与无关文件。

[私有暂存目录](../../engine/src/package_workspace/staging.rs)位于工作区外，与工作区在同一卷上。安装成员前，引擎会写入[凭据](../../engine/src/package_workspace/install.rs)，绑定原工作区位置、所有者标记、目录、成员路径、文件身份和字节内容。凭据只在原位置有效，不授予访问媒体、发布修改或恢复草稿的权限。

[恢复时的清点逻辑](../../engine/src/package_workspace/recovery/snapshot.rs)仍会逐一核对新增成员。未被选中的成员缺少匹配凭据时，打开失败。凭据只允许单独解包已核验的保存版。不能从安装未完成的工作树导入草稿，也不能据此删除文件。[直连会话](../../engine/src/package_workspace/recovery.rs)会保持旧工作区的锁。受管恢复在所有者备份整个目录前重新核对凭据。

## 验证与限制

[安装测试](../../engine/src/package_workspace/draft/publish/tests.rs)在写入媒体或不透明数据块后中断，在工作区外保留临时文件，并验证篡改凭据或用相同字节替换成员的情况。[身份测试](../../engine/src/package_workspace/draft/tests/identity.rs)在两份资源索引交接期间中断。[恢复测试](../../engine/src/package_workspace/recovery/tests.rs)检查无关文件、文件别名和权限变化是否仍会阻止恢复。

临时夹具回归在 Apple Silicon 上通过，覆盖了[不透明 ARA 归档的暂存](../../engine/src/package_workspace/draft/tests/ara.rs)、清单切换前后和凭据权限变化。测试复现了各中断点留下的文件，未模拟断电、运行插件或验证 Windows 文件共享行为。手动重链媒体和主动清除资源有独立的写入路径。

相关问题 · [关闭窗口后工程包无法再次打开](fc273f1b-bfc1-49ac-801a-47134331eeab-legacy-draft-recovery.zh.md) · [直连保存可能发布另一位编辑者的文本](9fe6ce27-bbf6-44bd-b36b-d6e727f49874-direct-save-source.zh.md)
