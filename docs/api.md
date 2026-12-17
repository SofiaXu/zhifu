# 知府 HTTP API v1

同源端口 8080，下表均以前缀 `/api/v1` 调用。请求和返回值为 JSON，成功直接返回对象或数组，空操作返回 `{"ok":true}`。错误返回 `{"error":"说明"}`。非公开接口传 `Authorization: Bearer <token>`。除特别说明外，时间为 RFC3339，ID 为 UUID，容量为字节。私人笔记和研究摘要接口另见[同步契约](sync.md)。下文的「团队」表示本实例内所有有效成员。

## 账号

- 公开 `GET /health` 返回 `{ok:true}`。公开 `POST /auth/login` 传 `{username,password}`，`POST /auth/register` 加 `invite`，均返回 `{token,user}`。用户名 2–64 字符，允许字母、汉字、数字及 `_.-@`。admin 和 system 为保留名，初始用户名 `admin`。密码至少 12 字符。
- `GET /me` 返回 User。User 为 `{id,username,role,disabled,quota_bytes,usage_bytes,created_at}`，角色 `admin` 或 `member`，用量只计私人同步区。`POST /auth/logout` 注销当前令牌。

## 团队

- `POST /team/submissions` 传 `{title,body,source,client_id?,corrects?}`，source 为非空来源说明，client_id 为任意稳定客户端幂等标识，省略时按内容计算。同用户同键同内容重复提交返回相同结果。纠错时传已有条目 ID 为 corrects，经队列追加修订。只接受授权的脱敏文字，不传私人对象 ID 或附件。返回 Submission。
- `GET /team/submissions` 返回本人的 Submission 数组。`POST /team/submissions/{id}/withdraw` 撤回本人投稿，管理员可代撤，返回 ok。
- Submission 为 `{id,title,source,status,entry_id,created_at,updated_at,attempts,error}`，entry_id、error 可空。status 为 `queued|running|retrying|published|failed|cancelled|withdrawn`。列表按最新时间倒序。
- `GET /team/entries?q=关键词&limit=100&offset=0` 返回当前已发布 Entry 数组，无 q 返回最近更新。limit 默认 100、范围 1–100，offset 从 0 开始。Entry 为 `{id,title,body,status,tags,revision,updated_at,sources,related}`。tags 为字符串数组，related 为团队条目 ID 数组。sources 为 `{submission_id,title,source}` 数组。status 为知识的中文可信状态。
- `GET /team/entries/{id}` 返回 Entry 加 `history`（含当前版本的 Entry 数组，最新在前）。`GET /team/sources/{id}` 按 submission_id 读取已发布且未撤回的原始文字 `{id,title,body,source,created_at}`。
- `POST /team/ask` 传 `{question}`，返回 `{answer,citations,fallback}`，citations 为 `{id,title,revision,excerpt}` 数组，id 指向团队条目，fallback 为布尔值，降级时直接展示检索依据。

## 团队索引增量

`GET /team/index?after=0&limit=50` 仅向登录成员返回团队已发布条目的变化。参数只允许 `after`、`limit`、`epoch`、`until`，不传搜索词、私人资料或项目名。limit 为 1–100，默认 50。

- 返回 `{epoch,head,cursor,items,offline_hours,server_time,expires_at}`。items 中每项为 `{revision,id,entry}`。外层 revision 是变更序号，每个条目只保留其最新变更，序号可以跳跃。entry 是完整的当前 Entry，撤稿且无有效版本时为 null，客户端必须从索引移除该 ID。
- 首次读取从 0 开始，后续页传 `after=cursor`、相同的 `epoch` 和 `until=head`，到达 head 后完成一轮。下次更新保留 epoch 和游标，去掉 until。分页期间索引变更或版本不符会返回 409，清空后重新读取。未完成整轮不得使用部分结果。
- server_time 和 expires_at 为 Unix 秒。有效期取服务端上限、令牌剩余期限和用户选择中的最小值。401、403、退出或切换登录必须清除缓存。离线使用和撤稿传播见[同步契约](sync.md#团队索引缓存)。

## 管理

- `GET /admin/users` 返回 User 数组。`PATCH /admin/users/{id}` 传 `{disabled?,role?,quota_bytes?}`，返回更新后的 User。不能停用自身或取消自身权限。
- `POST /admin/users/{id}/revoke` 撤销该用户全部会话令牌，返回 ok。
- `POST /admin/invites` 无需请求体，返回 `{invite,expires_at}`，限用一次，七天有效。
- `GET /admin/jobs` 返回 Submission 数组，每项另含 username。`POST /admin/jobs/{id}/cancel` 取消未发布的任务，`POST /admin/jobs/{id}/retry` 重试失败、取消的任务或重新整理已发布投稿。id 与投稿一致，均返回 ok。
- `POST /admin/entries/{id}/rollback` 传 `{revision}`，追加旧版本的副本，返回 ok。无法恢复含撤回来源的版本。
- `GET /admin/settings` 返回 `{model,paused,concurrency,daily_tokens,review_days,offline_hours,configured}`，`PATCH /admin/settings` 传需调整的字段，返回完整设置。configured 只读。模型可用 `deepseek-flash` 或 `deepseek-v4-pro`，并发 1–8，日预算 1,000–1,000,000,000 token（UTC），复核周期 0–365 天，0 表示不自动复核。paused 暂停后台领取任务。offline_hours 是离线索引上限，默认 24 小时，范围 0–168，0 禁止离线持久化。
- `GET /admin/stats` 返回 `{users,entries,queued,running,failed,tokens_today,storage_bytes,private_bytes,db_ok}`，storage_bytes 为数据库大小。
- `GET /admin/audit` 返回 `{id,actor,action,target,created_at}` 数组，actor 为用户名或 system，target 为对象标识。私人研究摘要新增仅记 member、record.append、private，隐藏账号和摘要细节。
