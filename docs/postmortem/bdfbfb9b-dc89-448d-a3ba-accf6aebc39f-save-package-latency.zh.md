# 反复启动 Git 拖慢工程包保存

[English](bdfbfb9b-dc89-448d-a3ba-accf6aebc39f-save-package-latency.md) | 中文

## 触发条件与测量

在 Windows 上使用 `a1cf89c4` 的调试构建，打开 Sketch 的独立副本，添加一条音轨后按 Ctrl+S。静态发现期间，从按下 S 键到观察到外层工程包修改时间变化，五次耗时分别为 946.6、690.1、732.7、840.9 和 719.3 毫秒，中位数为 732.7 毫秒。这个计时止于工程包替换，桌面显示保存成功的时间更晚。

另外两次采样时有编译任务同时运行，分别耗时 3,326 和 3,725 毫秒。已有历史的工程在替换前依次启动了七个 Git 进程，替换后又启动了一个。每个进程持续 267–535 毫秒，合计占这两次延迟的大部分。对比结果时要区分编译和静态发现的运行状态。

## 原因与修正

[准备 Git 历史](../../engine/src/session/version_git.rs)时，引擎分别启动命令来枚举引用、列出树、读取数据对象、导入新数据对象、构建树、写入提交和预留发布引用。[命令执行器](../../engine/src/session/version_git/runner.rs)还会在每次启动前校验仓库。

当主分支引用单独存放，且没有打包引用或待恢复的发布记录时，[快照读取器](../../engine/src/session/version_git/tree.rs)通过一次 [git cat-file 批量读取](https://git-scm.com/docs/git-cat-file)核对提交类型，并对照原工程包检查整棵树的顺序、文件模式、名称、大小和每个数据对象的内容。引用缺失或异常时仍由 Git 枚举引用并执行恢复检查。一次 [git fast-import 导入](https://git-scm.com/docs/git-fast-import)会写入新版本所需的对象，首次保存时还会一并写入初始父提交。导入使用随机临时分支名，结束前重置该分支。两次引用事务仍分别在替换工程包前预留候选提交，在替换后推进主分支。

[托管保存](../../engine/src/session/drafts/publish.rs)还曾两次创建稀疏工作副本并编码相同的候选包。现在，[发布逻辑](../../engine/src/package_workspace/draft/publish.rs)将不可变的编辑内容、目标清单和完整预览摘要绑定到原工程包版本。预览字节只需写入一次，替换前仍会复核共享文件、暂存文件和原包。优化保存时要保留这些检查，包括[直连保存的原文核验](9fe6ce27-bbf6-44bd-b36b-d6e727f49874-direct-save-source.zh.md)和 [Windows 文件身份检查](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.zh.md)。

## 验证与局限

静态检查显示，在未启用历史清理时，首次保存改动和后续常规保存都在替换前启动三次 Git，替换后启动一次。[历史测试](../../engine/src/session/version_git/tests.rs)限制准备阶段的启动次数，并覆盖导入中断、既有引用、异常目录树、HEAD 改动、打包引用、重复保存和恢复。[工作区测试](../../engine/src/package_workspace/draft/tests/history.rs)检查候选工作副本只创建一次，还覆盖媒体变化、历史不一致、重试，以及拒绝已过期或属于其他工程包的预览。

上述次数来自代码路径。编译、测试执行和修改后的 Windows 耗时仍待验证。复测时应在工程副本上重复相同的加轨操作，单独记录首次保存，分别计时到工程包替换和桌面确认。重新打开后核对保存内容和 Git 父提交。
