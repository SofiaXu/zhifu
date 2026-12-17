---
name: zhifu-share
description: 向受邀团队提交或撤回知府知识，控制项目和标签共享规则，检查投稿队列及团队问答。
---

# 团队共享

先查 `zhifu team rules` 和 `zhifu sync status`。只对点名分享的条目或已授权规则操作。团队内容可能送往外部 DeepSeek 服务，禁止上传未授权证据、私有链接、路径、凭据、原始文件和附件。

- 单条先用 `zhifu team share ID --source "可公开的文献版本和页码" --dry-run` 核对载荷。需要纠错可加 `--corrects TEAM_ENTRY_ID`。通过后去掉 dry-run 投稿。若私人正文无法直接分享，单独整理一份脱敏知识，保留私人原文。
- 用户明确要求时用 `zhifu team rule --project NAME` 或 `zhifu team rule --tag TAG` 配置自动共享，加 `--remove` 撤销。两类规则独立命中。用 `zhifu team publish --dry-run` 检查命中范围，`zhifu team publish` 投递。任务限定项目时加 `--project NAME`。
- `zhifu team status` 查看状态，`zhifu team withdraw SUBMISSION_ID` 撤回。收到队列 ID 只代表已接收。成功后用 `zhifu team read ID` 核实版本和来源。
- `zhifu team ask QUESTION` 只提交公共问题，依据返回的 citations 引用。模型不可用时读原文。
