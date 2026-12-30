# Velto 开发约定

[English](AGENTS.md) | 中文

## 规划与跟踪

按[领域阅读顺序](docs/domain.zh.md)查找相关术语、决策和实现。修改代码、依赖或构建配置前，[检索开放和已关闭的 Issue](docs/issue-tracker.zh.md)。已关闭的 Issue 仅供查阅。评估任务时遵循[分诊标签映射](docs/triage-labels.zh.md)。

Issue 和 PR 的标题、正文、评论、评审和回复一律使用英文，草稿也一样。代码注释和文档注释均使用英文，示例代码也遵循此约定。

## 问题复盘

排查时可以按症状、报错原文或模块直接检索 `docs/postmortem/`。结合当前代码核对证据是否仍适用。

今后修复 Bug、纠正设计、代码或架构错误，或解决性能瓶颈后，**必须在 `docs/postmortem/` 中为后续代理留下复盘记录**。一个独立问题一篇双语记录。同一问题有新的修复或验证时补充原记录。相关但独立的记录用描述性标题直接互链。

每篇新记录随机生成一个小写 UUID v4，英文 `.md`、中文 `.zh.md` 和校验文件 `.i18n.yaml` 共用同一个 `<uuid>-<short-description>` 文件名前缀。后续保留原 UUID。标题只描述问题，省略 ID。文件名不含日期和流水号，不维护集中索引。

写明触发条件和症状、根因、修复、验证方法与结果，以及仍未验证的范围。引用相关源码和回归检查。用户需求变化与缺陷分开标明。遵循下文双语文档规则。

## 开发原则

1. 实现每项功能前先设计接口、数据和行为。根据实际情况明确输入、输出、错误、权限、单位和撤销语义。
2. 基础工作流应当开箱即用，即使脚本可以实现，也要内置提供。例如点拍测速、工程模板、批量导出和分轨导出。用户无需编写脚本、安装扩展或配置开发环境。内置功能、脚本、CLI、MCP 和 GUI 共用同一套公开接口。
3. 先核实现有公开接口能让用户实现什么。如果接口足够，琶音、扫弦等非基础创作算法、个性化组合和专用工作流交给用户自行开发。缺少能力时，补充最小且可复用的通用接口，并验证用户能否组合这些操作完成目标。
4. 为每个可编辑对象分配稳定 ID，区分原始对象及其各个实例。
5. 通过统一接口支持所有可调参数的查询、读取、写入和自动化。
6. 向脚本和 AI 客户端开放所有适合自动化的操作，尊重用户的信任决定并执行权限检查。
7. 内置 GUI、用户扩展、CLI 和 MCP 共用公开的工程操作接口，保持行为一致。
8. 允许用户自行注册动作、菜单、快捷键、面板和组件。每条绑定保留 `key`、`command` 和 `when` 字段，支持多段组合键。所有功能都禁止在业务逻辑、输入分发、回退逻辑或界面提示中硬编码快捷键。出厂绑定集中存放在可配置的共享资源中。动作触发和界面提示读取同一套当前生效的绑定。持久保存用户的改绑和解绑，包括清空后的空列表。仅在缺少设置时初始化，或在用户明确要求时恢复默认值。启动时不得重新添加已清除的绑定。提供可视化自定义面板编辑器。由用户决定启用、显示、隐藏、排列、停靠、分离或置顶哪些内置和自建面板。保存并恢复这些选择，提供恢复默认设置的入口。加载布局不得授予脚本权限。
9. 引擎负责实时执行、数据一致性和资源生命周期管理。普通脚本不得阻塞音频回调。
10. 根据真实用例验证扩展性，避免为假设需求提前设计专用接口。
11. 界面重排、移动、停靠等位置变化应提供动效，方便用户跟踪各项。遵循全局界面动效开关，关闭时立即显示最终位置。命中测试、选择、取消和提交不受动画中间帧影响。Velto 自有窗口和对话框都应提供可拖动的标题区域，移动模态窗时仍须阻挡底层交互。

## 修改代码

- **工程操作** 在 [engine/src/api.rs](engine/src/api.rs) 的 `Command` 定义参数，用 `#[schemars(description = "...")]` 提供英文说明，在 [engine/src/session.rs](engine/src/session.rs) 实现行为。GUI 操作面板与 MCP 工具清单由 `describe` 生成。新增按钮也要调用同一后端命令，确保 CLI 和 MCP 能完成相同操作。
- **前后端边界** 共享的数据结构和 WebSocket 客户端放在 [protocol/src/lib.rs](protocol/src/lib.rs)。由引擎负责工程读写、监听、播放和撤销。GUI、CLI 和 MCP 通过接口访问这些能力。
- **GUI 路径** 拼接文本时逐个用 [UiPath](ui/src/widgets/path.rs) 格式化文件系统路径，控件也可直接用 `display_path`。标签、启用和禁用时的悬停提示、诊断、消息和气泡都遵循此规则。可编辑路径使用 `path_field` 或 `path_list_field`。未编辑的输入、文件操作、请求、缓存键和身份比较保留原值。仅通过 `UiPath::raw()` 取出原始写法。保留设备和卷命名空间。禁止在任意文本或 JSON 中批量替换前缀。用模拟输入同时验证显示文本和请求原值。[CI 检查](tools/check_ui_paths.py)会检测直接将原始路径用于 GUI 文本的写法。
- **文本工程** 以当前工程格式为准，无需向下兼容旧版工程格式。删除仅为读取旧格式保留的分支。修改语法时对照[中文手册](docs/guide.zh.md)和[示例工程](assets/templates/Sketch.veltopack)。通过接口写入工程时，先核对 `revision` 并校验候选文本，在替换文件前再次核对磁盘原文。外部保存的内容无效时，报告诊断信息。如果之前成功加载过工程，保留最近一次有效的版本。局部编辑保留注释、换行和未涉及的文本。
- **实时音频** 在控制线程准备播放数据。音频回调保持有界，避免文件读写、网络请求、堆分配和阻塞等待。
- **语言与设置** 界面默认英文，提供简体中文。源码、测试、诊断和 API 说明统一使用英文。中文界面译文存放在[语言资源](assets/locales/)中，保持操作名、JSON 字段及工程语法稳定。[settings.rs](engine/src/settings.rs) 写入前核对设置文件自身的内容。本机偏好独立于工程版本号和共享撤销历史。桌面端单独记录时间吸附模式和网格间距的本地撤销步骤，仅在当前桌面会话中按操作顺序与工程编辑交替撤销和重做。

## 文件位置

根目录的 [README](README.zh.md) 提供快速上手入口。详细文档放在 `docs/`，素材放在 `assets/`，可执行脚本放在 `tools/`，示例工程放在 `examples/`。脚本根据自身位置定位项目根目录，用户传入的相对路径按调用目录解析。修改公开操作、工程语法或启动方式时，同步更新两种语言的手册。

## 双语文档

每份 Markdown 文档在同一目录维护三个文件。`name.md` 为英文版，`name.zh.md` 为简体中文版，`name.i18n.yaml` 记录核对过的各章节哈希值。任一语言都可以先写。用模型自身的语言能力结合上下文翻译改动章节，在同一次改动中更新另一版。若两版都有修改，先合并双方的改动再记录。

文档审查遵循 [review-docs](.agents/skills/review-docs/SKILL.zh.md)。配套脚本和参考资料随技能存放。所有审查子代理统一使用 `gpt-6.3-astra`，按各自任务的难度选择推理强度。

参照 README 在首个一级标题后放置语言切换链接。文内链接指向与当前文档同语言的版本。两版的标题层级、列表、表格、链接目标和代码块要对应。检查脚本直接比对代码块，不将其计入章节哈希。脚本无法判断译文质量。

使用 Python 3.10 或更新版本。在 PowerShell 中创建虚拟环境并安装文档检查和 GUI 路径检查的依赖，这两步只需执行一次。每次打开新终端时重新激活环境。

```powershell
python -m venv .venv
.\.venv\Scripts\Activate.ps1
python -m pip install -r .\tools\requirements-docs.txt
python -m pip install -r .\tools\requirements-ui-paths.txt
```

用 `--list` 定位变动的章节。核对两版内容后，用 `--write` 指定已核对的文档，并将更新的记录一起提交。`--write --all` 会确认整个仓库的文档。两种写法都不会翻译或改写 Markdown。[CI 工作流](.github/workflows/docs.yml)在推送和提交拉取请求时检查全部文档。

```powershell
python .\tools\doc_sync.py --list
python .\tools\doc_sync.py --write .\docs\guide.md
```

## 验证

从项目根目录执行与改动相关的检查。

```powershell
python .\tools\doc_sync.py
python -m unittest discover -s tools -p test_doc_sync.py
python -m unittest discover -s tools -p test_ui_paths.py
python .\tools\check_ui_paths.py
cargo fmt --all --check
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

修改源码后先构建。端到端测试通过 [debug_directory](tools/isolated_session.py) 定位调试程序，默认目录为 `target/debug`。输出根目录以 `CARGO_TARGET_DIR` 或 Cargo 元数据为准，另查 `CARGO_BUILD_TARGET` 是否指定了目标子目录。单独执行 `cargo test` 会跳过 `live_gui_parity`。端到端脚本会启动临时引擎，加上 `--gui` 后会额外运行这项测试，在无窗口的 egui 环境中模拟输入并与该引擎交互。手动验证写入时，使用工程副本、独立端口和临时 `-Settings` 路径，保护正在使用的工程与本机偏好。
