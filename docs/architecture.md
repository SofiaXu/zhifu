# 架构与数据契约

[文档索引](README.md) · [调研依据](plan/2026-12-18-zhifu/research.md)

本地 Agent 通过 Skills 调用 Rust CLI。CLI 在每次命令期间持有资料库文件锁。它把知识保存到 Git 工作树，附件写入本地对象目录，索引由 SQLite 提供。宿主负责调度和语言理解，CLI 不需要常驻进程。断网时仍可录入、检索和恢复本地历史。

服务端与 CLI 共用 zhifu-core 的文档和敏感信息检测。Axum 提供同源 API 和静态页面。PostgreSQL 保存账户、私人版本、附件分块、投稿、团队修订、模型用量和审计。服务端按身份筛选资料，受限的模型调用仅接收公共区选定内容。应用进程连接同一个数据库，因此运维人员及应用服务器必须可信。详细边界见[团队服务](server.md)。

## 文件与版本

| 位置 | 责任 |
| --- | --- |
| vault/sources | 只追加原始材料，修正另建来源 |
| vault/inbox | 等待整理的摘要与来源链接，成功后归档 |
| vault/knowledge | 可复用正文，引用完整证据链 |
| vault/topics | 根据标签生成的主题目录及 Markdown 链接 |
| vault/journal | 每次提交的操作、时间、条目 ID 和摘要 |
| vault/research | 只追加的研究摘要和证据指纹，单独授权交换，见[研究记录](research.md) |
| local/catalog、local/evidence、local/imports | 本机历史清单、过滤后的片段及回执，不进入 Git 或云端 |
| local/verification | 授权配方、实验副本和复验输出，仅保留在本机 |
| cache/team | 明确启用后的团队索引缓存，登录失效时清除 |
| objects | 摘要前两字符分桶，以小写 SHA-256 命名的附件 |
| index/search.sqlite | 派生全文索引、关系及对应 Git HEAD |
| state | 事务恢复、同步游标和会话、调度、项目扫描基线 |
| config.toml | 项目与共享许可，schema 为 1 |

文档格式 v1 在 UTF-8 Markdown 顶部使用 YAML，边界为独立的三连字符行。JSON 传输时正文作为 body 字符串。文件名为小写带连字符 UUID 加 .md，目录和 kind 一致。换行统一为 LF。

- schema、id、kind、title、status、project 和 updated 描述身份及当前版本。kind 为 source、inbox、knowledge 或 topic。updated 为 RFC3339 时间，用于本地提案检查，云端另分配修订号。
- aliases、tags 为字符串列表。links 每项含 rel 和目标 target。attachments 每项含 name、sha256 和 size 字节数。deleted 为逻辑归档标记。正文上限 8 MiB。公共投稿另有更低限制。
- 同次材料依项目、标题、文本、事件标识和附件清单确定稳定 ID。实验区分独立运行。修订保持原有 ID。知识关系按方向存储，可双向检索。[维护规范](knowledge.md)定义证据与修订原则。

## 写入与恢复

CLI 先校验变更，记录待完成事务，再逐文件以同目录临时文件替换并创建 Git 提交。提交成功后移除待完成事务，刷新派生索引。意外退出后下一命令重放同一事务 ID 和内容。若索引对应的提交落后或文件不存在，检索时重新生成。外部直接编辑可变 Markdown 后主动运行 reindex。禁止手改来源、重写历史或让其他进程同时写同一 Git 工作树。附件与 Git 分开，单独复制 Git 仓库无法恢复全部数据。

SQLite 使用 FTS5 trigram，标题权重高于元数据和正文。短于三字符的查询走子串匹配。关系表由 Markdown 重建。研究图谱从独立的摘要文档派生，追加前写入 research.pending，恢复时按内容 ID 重放。可选的本机 E5 模型以独立进程运行，向量索引可按需重建。仅本机历史清单承担盘点进度，不能当作缓存删除。

## 兼容与升级

产品仍为 0.1.0，`zhifu doctor` 的 build 字段区分 research-02 构建。本地 state/format、配置 schema、Note.schema、Record.schema 和历史清单 user_version 各自使用版本 1。扩展增加独立目录，旧笔记、附件和 HTTP v1 仍可复用。未知版本拒绝覆盖。服务器先做[离机备份](operations.md)，再由 SQLx 在已有迁移之后执行 003_exchange，增加摘要交换和索引事件。不得改写已发布脚本。建议先升级服务端，旧实例缺少新增接口时本地检索仍可使用。

用新发行包内的程序，安装前对已有资料库执行 `zhifu checkpoint --to NEW_DIR`。目的地须为本机受保护位置下未存在、位于知识库外的目录。命令在锁内复制 Git、正文、附件、配置、原笔记同步基线、本地历史清单及证据和复验结果，逐文件校验，重建索引并核对 Git HEAD。该快照可能含敏感材料，禁止用于跨设备传输。可用旧版 `zhifu --home NEW_DIR doctor` 先检查副本，回退时保留新版库，单独使用已验证的副本。快照不包含登录、团队缓存、宿主定时、模型、当前复验执行许可及历史摘要交换授权，恢复使用时分别配置。旧程序只认识原笔记，不能整理新增研究资料。
