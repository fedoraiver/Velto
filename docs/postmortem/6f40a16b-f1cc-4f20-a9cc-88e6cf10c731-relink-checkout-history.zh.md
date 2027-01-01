# 工作副本重建后，链接修复步骤可能阻塞撤销

[English](6f40a16b-f1cc-4f20-a9cc-88e6cf10c731-relink-checkout-history.md) | 中文

## 触发条件与原因

托管保存或同步可能替换工作副本并保留撤销栈和重做栈。链接编辑不改变工程文本，但私有修复记录仍指向旧目录。撤销因此拒绝栈顶步骤，更早的文本编辑也无法撤销。新副本可能具有相同的清单，却没有原来的临时符号链接。

## 修正

[安装历史](../../engine/src/session/drafts/journal.rs)时，将两个栈与会话私有记录逐一核对。[链接发布逻辑](../../engine/src/session/media/relink/publication.rs)匹配步骤 ID、作者、操作、目标、名称和相同的源文本。重新绑定要求工程包和工程身份一致，授权仍然有效，且成员清单、链接清单原始字节、原件内容和临时链接状态均通过核验。无法证明归属的步骤会同时从栈和私有记录中移除。可移植历史排除链接修复。另见[托管草稿中的素材归属](90ddeed3-a119-4e3d-a1c2-d0ebb4fbb471-draft-media-members.zh.md)。

## 验证与限制

[工作副本回归](../../engine/src/session/media/relink/tests.rs)用无法证明归属的副本替换临时工程目录，分别检查两个栈，并确认前一个文本编辑仍可撤销。同文本回归检查对应步骤的撤销、重做和候选替换。在临时工程包中，`batch_relink_verified_checkout_requires_manifest_content_and_transient_link` 验证新副本通过核验后可以撤销和重做。临时链接缺失、清单不同或候选内容被替换时，修复步骤都会被剔除。迁移期间，外层工程包和候选文件保持原样。上述检查在 macOS arm64 上通过，尚未验证实际托管会话中的保存。
