---
name: zhifu-admin
description: 通过本地 Agent 管理自建知府的团队账号、权限、配额、模型预算、投稿队列、版本、审计和备份。
---

# 管理知府服务

通过 $zhifu-sync 登录受邀管理员账号。先核对服务器和身份，用 `zhifu admin stats`、`zhifu admin settings`、`zhifu admin jobs` 和 `zhifu admin audit` 定位问题。严禁绕过 API 读私人正文或查阅他人凭据。

- `zhifu admin users` 查账号。用 `zhifu admin invite` 产生单次邀请，安全交给请求者。不要自行发送。将含 disabled 布尔值、role（admin 或 member）或 quota_bytes 的 JSON 经 stdin 传给 `zhifu admin user UUID`。用 `zhifu admin revoke UUID` 撤销该账户的令牌。
- `zhifu admin pause` 或 `resume` 控制领取任务。用 `zhifu admin cancel ID` 取消任务，`retry ID` 重试或重新整理，`withdraw ID` 撤稿。用 `zhifu team read ID` 核对历史，`zhifu admin rollback ID REVISION` 追加恢复版本。纠错通过投稿队列。
- 把需要改动的 model、concurrency、daily_tokens、review_days 或 paused 字段组成 JSON，经 stdin 传给 `zhifu admin configure`。密钥和模型端点由部署环境控制。检查预算单位和调用失败原因，持续故障时暂停并报告。
- 经运维授权在 Compose 根目录使用 `sh scripts/backup.sh DEST` 备份或 `sh scripts/restore.sh SNAPSHOT` 恢复至空库。无主机访问时只报告可验证的状态。
- 对修改先核对目标和用户授权，事后读回状态和审计。禁止无边界批量重试。
- 可向 `zhifu admin configure` 传递 offline_hours，0 表示不允许持久离线缓存，最大 168。提醒管理员，离线设备要到重新联网或既有授权到期时才会失效。
