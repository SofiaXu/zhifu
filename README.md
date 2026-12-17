# 知府 Zhifu

知府帮助 Agent 记录论文来源、算法思路和每次实验的成败。换到另一个项目，可以查回当时的输入、适用条件与证据。发现基准错误时，Agent 可以修订结论、标记受影响的决策，并保留原始记录。

[下载 v0.1.0](https://github.com/SofiaXu/zhifu/releases/tag/v0.1.0) · [使用文档](docs/README.md) · [验收记录](docs/plan/2026-12-18-zhifu/README.md)

本地版提供离线 CLI、17 个 Agent Skills 和本机网页。数据保存在 `~/.zhifu`，可选自建服务用于多设备私人同步与团队协作。默认不上传、不采集未授权项目、不创建定时任务。

## 先在本机使用

先安装 Git。从发行页选择 `windows-x64.zip` 或 `linux-x64.tar.gz` 结尾的文件。Windows 与 WSL 共用一份 Windows 包。可用 PowerShell 的 `Get-FileHash` 或 Linux 的 `sha256sum` 对照同页的 `SHA256SUMS`。已有旧版库时先按[升级说明](docs/architecture.md#兼容与升级)验证快照。

解压后在包根目录运行对应命令。从源码安装需先构建 `cargo build --locked --release -p zhifu`，本机网页还需在 web 目录执行 `pnpm install --frozen-lockfile` 和 `pnpm run build`。

| 环境 | 安装命令 |
| --- | --- |
| Windows PowerShell | `./scripts/install.ps1 -AddToPath` |
| 同机 Ubuntu WSL 2 | 完成 Windows 默认安装后，在挂载的同一包目录运行 `sh scripts/install.sh --wsl` |
| 独立 Linux | `sh scripts/install.sh`，将 `$HOME/.local/bin` 加入 PATH |

安装只在用户执行时初始化专用数据目录、复制 CLI 和 Skills。重新打开终端和 Agent，运行 `zhifu doctor`，然后可以这样说：

> 使用 $zhifu-setup 为当前项目开启知府，只采集 docs、results 及提交摘要。私人保存。
>
> 使用 $zhifu-capture 记录这次计算失败，保留输入规模和基线，再用 $zhifu-organize 关联之前的优化。
>
> 使用 $zhifu-schedule 配置当前 Agent 的内置定时任务，每天 21 点增量整理，最多处理 20 条，仅异常提醒，先给我看试跑结果。

自动采集需先选择项目，启用 Codex Hooks 时另需在宿主中信任。调度要在宿主创建成功并绑定，单独保存配置不会启动任务。模型处理发生在所选 Agent 的运行环境，使用其模型服务时应考虑数据处理范围。

### 两台电脑已有大量研究历史

在两台电脑各完成一次授权。可把下面的例子交给本机 Agent，换成实际项目和可接受的预算。

> 使用 $zhifu-discover 盘点指定的 matrix 项目和其中的 Codex 会话，排除 internal 目录。先给我预览，暂不调用模型。
>
> 授权本机 Codex 使用其远程模型处理 matrix 的脱敏片段。使用 $zhifu-import 分批整理，保留失败实验，预算每批 20 条、8192 个估算输入 Token。以后用内置定时按这个预算继续。
>
> 已登录同一个自建账号。只授权 matrix 的历史摘要私人同步。使用 $zhifu-consolidate 汇合两台设备的研究，再用 $zhifu-reconstruct 检查基准错误影响的结论。不要投稿。

打开 `zhifu serve` 输出的本机地址查看进度、图谱、时间线、复现结果和统一检索。该地址含临时凭据，请勿转发。命令行可直接使用 `zhifu recall 矩阵分块` 和 `zhifu research overview`。

[历史来源和授权](docs/imports.md) · [研究记忆、语义检索与 MCP](docs/research.md) · [复现实验与 Lean](docs/reproduction.md) · [本机网页](docs/web.md)

## 服务器版

使用 Linux Docker Compose。先在私有目录执行 `sh scripts/configure.sh` 生成本机 .env，妥善保管初始管理员密码。按需设置 DEEPSEEK_API_KEY，执行 `docker compose up -d --build` 后从 [本机网页](http://127.0.0.1:8080) 访问。首次账号为 admin。对外访问前按[部署与运维](docs/operations.md)配置 HTTPS、备份及安全边界。

私人同步使用可信服务器，服务端可读取正文。公共投稿和团队问题会通过部署方配置的模型端点处理。未配置模型时可用私人同步与资料检索，队列保留待整理内容。

## 开发

使用 Rust 2024 工具链、Git、Node.js 和 pnpm 12.16.1。运行 `cargo build --workspace --locked`、`cargo test --workspace --locked`。在 web 目录运行 `pnpm install --frozen-lockfile` 和 `pnpm run build`。完整验证、真实数据库测试与打包详见[验证指南](docs/verification.md)。

[正式文档](docs/README.md) · [开发约定](AGENTS.md) · [首版交付状态](docs/plan/README.md)

## 许可证

知府采用 [MIT 许可证](LICENSE)。随客户端打包的第三方组件适用各自的许可证，详见发行包中的 `THIRD-PARTY-NOTICES.txt` 和 `RUST-LIBRARY.html`。
