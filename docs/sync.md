# 私人备份与同步

[文档索引](README.md) · [知识维护规范](knowledge.md)

知府的私人库使用可信自建服务。服务端保存可读取的正文、修订和附件，网页可以搜索自己的资料。普通用户和管理员通过私人接口都只能读取自己账号的数据。数据库维护者和持有服务器备份的人具有读取明文的能力。部署前需确认可以信任他们。私人同步不会调用团队整理模型，也不会创建公共投稿。

## 在设备上启用

先通过网页接受邀请并创建账号。每台设备初始化自己的本地库，登录同一账号即可同步。Windows 和同机 WSL 使用同一份 Windows 库和同一个凭据。

```text
zhifu init
zhifu sync login --server https://knowledge.example.org --username alice
zhifu sync status
zhifu sync run --project optimizer
zhifu sync run
```

- 登录时在终端输入密码，自动化可加 `--password-stdin` 从标准输入读取一行。密码和令牌不能放进命令行、笔记、模型上下文或日志。服务器地址必须用 HTTPS，回环地址可以用 HTTP。客户端拒绝重定向。
- 登录只建立会话。首次同步会把本地库绑定到服务器地址和账号 ID。切换账号请为新账号使用独立的 `--home` 目录。单独运行 `zhifu sync` 等同于 `zhifu sync run`，会双向同步全部项目。希望只同步部分项目时，每次指定 `--project`，范围按笔记的项目名精确匹配。
- `sync status` 读取本机配置、游标和上次登录信息，离线也能查看。Windows 使用当前用户的 [DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) 保护会话，原生 Unix 使用仅限当前用户读取的凭据文件。所有同步状态位于知识库根目录的 `state/sync-v1/`，不进入 Git。登录过期后重新登录即可沿用原有进度。
- `zhifu sync logout` 请求服务器撤销令牌，并删除本机凭据。返回 `remote_revoked=false` 时未确认远端撤销，可由管理员撤销该账号的会话。退出登录保留库的绑定、进度和已有内容。

## 附件与配额

每个附件的默认自动传输上限为 64 MiB。可分别设置全局默认值和项目覆盖值。

```text
zhifu sync set-limit --mib 64
zhifu sync set-limit --project optimizer --mib 256
zhifu sync run --project optimizer
```

超限时只同步文件名、大小和 SHA-256。调高上限后，在有原文件的设备再同步一次，其他设备随后就可下载。相同内容在同一账号内复用，任一项目已上传的内容在该账号内都可用。项目阈值用于控制传输量，不能代替访问权限。

查看结果中的 `transfers.skipped` 和 `transfers.missing`。前者列出超限摘要，后者列出本机与服务器都没有完整副本的摘要。**这两类附件可能尚未备份，请保留原件。** 上传和下载按 1 MiB 分块，最后一块按实际长度传输。网络中断时客户端有限重试，仍失败可重新运行同一命令续传。两端在完成时校验整个文件的 SHA-256。

私人配额包括所有历史修订和研究摘要的 JSON 字节数、每份去重附件的完整大小和未完成上传预留的大小。超过七天没有进展的未完成上传在账号下次成功写入时清理。归档一条记录仍会保留历史。遇到 HTTP 507 时请联系管理员调整配额。

## 脱敏研究摘要的独立授权

默认只保存在本机。普通 `sync run` 不传送研究摘要。用户决定分享给自己的受信任服务器后，在已登录同一账号的每个设备上执行一次项目授权，再单独运行交换。

```text
zhifu exchange status
zhifu exchange allow --project optimizer
zhifu exchange run --project optimizer --limit 20
zhifu exchange revoke --project optimizer
```

授权绑定服务器、账号和单一项目，不随采集、宿主分析或团队投稿自动开启。项目名精确匹配，上传仅接受经双方校验的 Record，包含短摘要、证据指纹、事件标识、实验条件和关联等。接收端不枚举原始会话或源文件。未知字段、已知敏感标记及本机绝对路径会被拒绝。自动校验无法识别所有原文和隐私信息，生成摘要时仍须遵循[知识维护规范](knowledge.md)。

客户端按项目读取固定上界的变更页，逐条校验内容 ID 和来源范围，本地提交成功后保存游标。上传按完整内容 SHA-256 去重，同一试验重传不会重复占用配额。独立运行、意见冲突和纠错各有自己的 ID，保留关联。中断后重复运行即可续传。`--limit` 是每页大小，默认 20，范围 1–100。输出中的 pushed、pulled 分别是本次在远端、本机新增的条数。

撤销授权会清除当前项目的本机交换游标，保留已存摘要和账号绑定。重新授权时从头核对。切换到其他账号请使用新的本地库。普通 `sync recover` 仅恢复普通资料，恢复脱敏研究记录时还须为各项目授权并运行 `exchange run`。

## 团队索引缓存

统一检索可读取[已发布的团队索引](api.md#团队索引增量)并在本机匹配。远端只收到索引分页参数和登录令牌。显式执行 `team search` 或 `team ask` 才会把该团队检索词或问题发送到服务。

```text
zhifu exchange index
zhifu exchange cache --hours 12
zhifu exchange status
zhifu exchange cache --hours 0
```

- 默认只在本次调用内使用，不保存索引。显式设置 1–168 小时后才向磁盘写入当前会话的副本，0 立即关闭并清除。状态的 requested_hours 为本机选择，effective_hours 为团队策略限制后的小时上限，expires_at 为实际截止时间的 Unix 秒。令牌更早过期时提前失效。
- 客户端每次使用都先向服务核验权限并增量刷新。只有首次连接失败且本机仍有有效副本时才回退。收到 401 或 403、退出登录、换号或重新登录都会清除团队缓存授权。原始资料和本机研究摘要不进入团队索引。索引存于 `cache/team/`，授权存于 `state/exchange-v1/`，两者均不进入 Git 或私人同步。
- 撤稿和管理员调整由下一次联网刷新传递。离线设备在已有授权期内可能仍能看到旧版本。需即时撤销的团队应将离线上限设为 0 并等待既有授权耗尽。该设置无法远程删除成员此前另行复制的内容。

## 冲突与恢复

服务端为每个账号独立分配递增的修订号。同步固定本轮读取上界，按页获取变更，每条记录仅传该区间内的最新版本。项目游标独立，全库同步仍能看到其他项目。客户端在本地 Git 提交成功后推进游标。上传使用基础修订号检查并发写入。若其他设备先提交，客户端重新拉取并协调变更。

- 两边都修改时，以最后共同修订为基础，自动合并正文中互不相交的行及互不冲突的元数据字段。记录的本机时间只作说明。
- 同一段修改不兼容，或删除与编辑并发时，保留服务端修订，并将本机版本另存为带 `conflicts_with` 关联的新 ID。结果中的 `conflicts` 列出新增记录。来源快照或类别发生 ID 碰撞时保留原件，额外留下双方副本。已删除版本可从历史核对。
- 使用 `zhifu delete ID` 归档可变记录。直接移走 Markdown 文件不能表达同步删除。

```text
zhifu sync history ID
zhifu sync restore ID --revision 12
zhifu sync recover --to ../zhifu-recovered
```

用实际 UUID 替换 `ID`，修订号取自 `history`。历史每页 50 个版本，可用 `--offset 50` 查看下一页。`restore` 将所选版本另存为新 ID，保留 `restored_from` 关联。原记录不变，新副本可在后续同步时上传。

`recover` 在当前库以外的空目录重建一个独立知识库，读取本轮快照中每条记录的当前版本，包括删除标记，并尝试下载这些记录引用的全部云端附件。恢复中断时可对同一目录重新执行。完成后核对结果中的缺失清单，并用 `zhifu --home ../zhifu-recovered doctor` 检查。恢复库有自己的 Git 历史，不携带登录凭据、调度配置或未上传的资料。较早的修订仍保留在服务器。服务器维护者还应定期备份整个 PostgreSQL 数据库并演练独立恢复。

## HTTP 接口 v1

路径以下均相对 `/api/v1`，通过 `Authorization: Bearer <token>` 鉴权。修订对象包含 `revision`、`created_at` 和共享的 `Note`。错误用相应 HTTP 状态和 `{"error":"…"}` 返回。

| 方法与路径 | 行为 |
| --- | --- |
| `GET /private/changes?after=0&limit=20` | 返回 `head`、`cursor`、`items`。翻页把上一页的 `cursor` 用作 `after`，第一页的 `head` 用作 `until`。到达上界即可停止。 |
| `POST /private/notes` | 提交 `{base,note}`，新记录填 `base=0`，成功返回修订对象。重复提交当前内容不会新增修订。过期的基础修订返回 409。 |
| `GET /private/notes` | 支持 `q`、`project`、`include_deleted`、`limit`、`offset`，返回 `{items,total}`。默认排除已删除记录。 |
| `GET /private/notes/{id}` | 读取该记录的最新修订。 |
| `GET /private/notes/{id}/history` | 按修订号倒序分页，支持 `offset`、`limit`，返回 `{items,total}`。 |
| `GET /private/notes/{id}/history/{revision}` | 读取指定历史版本。 |
| `GET /private/objects/{sha256}/status` | 返回以字节计的 `size`、`received` 和布尔值 `complete`。不存在时返回 404。 |
| `PUT /private/objects/{sha256}?size=N&offset=K` | 请求体为一个二进制分块，返回当前进度。首次从 0 开始，后续使用服务端确认的偏移。 |
| `GET /private/objects/{sha256}` | 下载完整附件，传 `offset=K` 时只返回该位置的一个分块。未完成或无权限的对象返回 404。 |
| `POST /private/records` | 传 `{project,record}`，项目必须与 Record 一致。返回 `{id,revision,created}`。内容已存在时原样确认，不追加。 |
| `GET /private/records?scope=SHA256&after=0&limit=20` | scope 为项目名 UTF-8 字节的 SHA-256 小写十六进制摘要，亦可改传 project 原名。二选一。返回 `{head,cursor,items:[{id,revision,record}]}`。各账号各项目游标独立，后续页传上一页的 cursor 作为 after、首页的 head 作为 until。 |

## 验证

运行 `cargo build --locked -p zhifu -p zhifu-server` 后，使用 `python scripts/verify-exchange.py` 通过 Docker 创建独立 PostgreSQL，验证多设备授权、项目限制、断点重放、账号隔离、配额、撤稿、令牌失效和离线时限。使用临时资料库和本机模型替身。

日常使用 `cargo test -p zhifu sync::` 和 `cargo test -p zhifu-server private::`。双设备集成测试会在一次性测试服务上创建受邀账号并调整该账号的配额。将 `ZHIFU_TEST_SYNC_URL` 指向本机专用服务的 `http://127.0.0.1:端口`，通过环境注入对应的 `ZHIFU_TEST_SYNC_ADMIN_PASSWORD`，执行 `cargo test -p zhifu sync::tests::private_two_devices -- --ignored`。禁止指向实际用户库和生产服务。
