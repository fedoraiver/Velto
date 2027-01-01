# Case-sensitive volumes reject a distinct project name

English | [中文](ba47a28a-40de-430b-ab4b-41076f8f1a6f-case-sensitive-project-creation.zh.md)

The Manager ignored case and treated two distinct names in one directory as identical. Compare existing file identities first, including hard links. For a missing registered leaf, keep exact matching on a confirmed case-sensitive Mac volume. If the volume cannot be queried, refuse an ambiguous creation.

[`manager.rs`](../../manager/src/manager.rs) · [`manager.rs`](../../local/src/manager.rs) · [`tests.rs`](../../manager/src/manager/tests.rs)

`macos_creation_respects_the_volume_and_existing_object_identity` passed with simulated volume rules. No user volume was changed or live Manager launched.
