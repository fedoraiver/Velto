# 分诊标签映射

[English](triage-labels.md) | 中文

待分诊队列只查开放 Issue。用户指定 PR 时，直接根据该 PR 的改动和讨论分诊。调整标签前先核对对象类型。GitHub 标签使用下表原名，Issue 和 PR 的所有更新均用英文撰写。

## 确定下一步

| 状态 | 使用条件 | 下一步 |
| --- | --- | --- |
| `needs-triage` | 新报告或补充后的报告需要维护者评估。 | 核对范围，判断交给谁处理。 |
| `needs-info` | 缺少报告者掌握的信息，暂时无法继续判断。 | 明确需要补充的证据，收到后转回 `needs-triage`。 |
| `ready-for-agent` | 目标、范围和验收条件明确，代理能独立完成。 | 交接相关依据和验证方法。 |
| `ready-for-human` | 工作需要人工执行。 | 指明需要人完成的动作，例如在指定设备上试听。 |
| `wontfix` | 维护者已确认不再跟进。 | 关闭前在开放 Issue 中记录原因。 |

完成分诊后，每条 Issue 都有一个[类型标签](issue-tracker.zh.md)和上表中的一个状态标签。状态变化时，替换原状态，保留类型和其他标签。标签改名时，同步更新本表和仓库的 GitHub 标签。

## 标记待评审的工作

当实现覆盖 Issue 的范围且可以评审时，在 GitHub 的 **Development** 区域关联 PR 和 Issue。给两者都加上 `ready-for-review`。这个附加标记与原分诊状态并存。启用[自动关闭](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/managing-auto-closing-issues)后，关联 PR 合入默认分支时会关闭 Issue。后续跟进前先核对实际状态。
