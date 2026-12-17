# 技术取舍

- 参考 [LLM Wiki](https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f)、[PROV](https://www.w3.org/TR/prov-primer/) 和 [MLflow](https://mlflow.org/docs/latest/tracking/) 分开原始证据、修订知识和派生索引。Rust CLI 配合 Git 无需常驻服务。SQLite [FTS5](https://www.sqlite.org/fts5.html#the_trigram_tokenizer) 的短词需另查。首版不引入向量服务。
- [WSL 互操作](https://learn.microsoft.com/en-us/windows/wsl/filesystems) 允许同机复用 Windows 进程，避免[锁协议差异](https://www.sqlite.org/howtocorrupt.html#two_processes_using_different_locking_protocols)。借鉴 Joplin 的[游标](https://joplinapp.org/help/dev/spec/server_delta_sync/)和[三方合并](https://joplinapp.org/help/dev/spec/conflict_auto_merge/)。
- 遵循 [Agent Skills](https://agentskills.io/specification)，优先用[内置任务](https://learn.chatgpt.com/docs/automations)与[授权 Hooks](https://learn.chatgpt.com/docs/hooks)。调度能力与知识操作独立。
- 单团队采用 Axum、SQLx 和 PostgreSQL [短事务队列](https://www.postgresql.org/docs/current/sql-select.html#SQL-FOR-UPDATE-SHARE)，React 呈现公式和版本。可信自建服务可查私人库。根据 [OWASP RAG](https://cheatsheetseries.owasp.org/cheatsheets/RAG_Security_Cheat_Sheet.html)，采用 [DeepSeek 结构化输出](https://api-docs.deepseek.com/zh-cn/api/create-response/)限制模型权限。[官方通用 Harness](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/bundle/sdk-minimal/README.md) 携带 Shell，不适合作为公共投稿直接执行器。

## 0.1.0 研究功能补充

- [Codex App Server](https://github.com/openai/codex/blob/main/codex-rs/app-server/README.md) 通过本机只读分页接口发现授权工作目录中的会话，另支持文件导出。采用独立目录和摘要同步协议，防止旧客户端枚举笔记时带出历史原文。
- [多语言 E5 模型卡](https://huggingface.co/intfloat/multilingual-e5-small)用于确认编码前缀、池化与维度。选择按需启用的 CPU 推理子进程，基础安装不捆绑模型权重。团队索引拉至本机，避免上传私人查询。
- [MCP 工具接口](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)只暴露四种项目读取操作。权限由服务端逐次判断。实验执行与知识检索完全分离，参考 [OWASP 容器安全指南](https://cheatsheetseries.owasp.org/cheatsheets/Docker_Security_Cheat_Sheet.html)限制权限和资源，参考 [Lean 公理依赖](https://lean-lang.org/doc/reference/latest/Axioms)区分占位与实际验证。
