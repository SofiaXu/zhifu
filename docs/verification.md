# 开发验证和交付

[文档索引](README.md) · [开发说明](../AGENTS.md)

本地验证使用独立资料库及随机数据库。禁止向真实账户投递测试知识。以下工具不会要求生产模型密钥。Windows 和 Linux 构建均需 Git 与 Rust/C 工具链。Python 验证脚本使用 3.11 以上版本。

## 按需验证

| 范围 | 命令与证据 |
| --- | --- |
| Rust | `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked` |
| 真实数据库 | [服务端集成](server.md#验证)在专用 PostgreSQL 中验证权限、队列、异常与撤稿 |
| 双设备研究案例 | 先 `cargo build --workspace --locked`，再 `python scripts/verify-flow.py`。本机 Docker 临时启动独立 PostgreSQL，模型为本地 Responses 替身，验证同步、纠错、授权投稿和引用问答 |
| 历史导入与跨项目检索 | 构建后执行 `python scripts/verify-history.py`。两个独立资料库导入合成对话和实验日志，使用固定的改写摘要模拟宿主。对照临时 PostgreSQL 核验重叠事件去重、独立实验保留、分页中断恢复、基准纠错、下游复核、跨项目检索与隔离 |
| 摘要授权与团队索引 | 构建后执行 `python scripts/verify-exchange.py`。用临时 PostgreSQL 和回环代理验证账号与项目边界、配额、断点、撤稿、撤权、离线有效期和审计。脚本中的团队整理使用本地模型替身 |
| Windows 与 WSL | `cargo build --locked --release -p zhifu` 后执行 `python scripts/verify-wsl.py`。需要 pwsh、Ubuntu WSL 2，其他发行版名称可设 ZHIFU_WSL_DISTRO |
| Codex | `python scripts/verify-codex.py` 在临时账户目录下用本机 CLI 和回环响应替身检查 Skill 发现及显式加载，未创建用户任务 |
| Codex 历史 | `python scripts/verify-codex-history.py` 在隔离的 CODEX_HOME 创建两组模拟任务，确认实际 App Server 只返回选定项目的会话 |
| 旧版快照、MCP 和语义 | `python scripts/verify-upgrade.py --old OLD_EXE` 用指定旧版与新版 release 验证升级、回退、任务及只读边界。传 `--model PATH` 额外验证本机 E5 跨语言召回和校验失败降级，目录包含经核对的模型及分词器 |
| 多批次存量资料 | `python scripts/verify-volume.py` 使用 release CLI 盘点 2048 条合成会话，验证重复领取保护、提交重放、跳过未变文件和增量续扫 |
| 隔离复验 | `python scripts/verify-reproduction.py --lean-image IMAGE` 需要本机 debian:bookworm-slim 与已装 Lean 的测试镜像。省略 Lean 参数仅检查普通复验、超时、输入保护和撤销 |
| 网页 | 见[网页工作台](web.md)，包括桌面与移动版的 Playwright 测试 |
| 容器 | 在 Linux 主机执行 `sh scripts/verify-compose.sh ./artifacts/zhifu-linux`。使用随机项目名与临时卷，测试登录、管理、快照、空库恢复、附件字节及拒绝覆盖，结束后清理本次项目。需要 Docker、curl、OpenSSL、Python 及 Git |
| 文档 | `python scripts/check-docs.py` 检查 Markdown 链接、章节锚点和模板残留。另核对忽略路径及安装说明，在 Git 项目中检查对应 Git 差异 |

## 打包

Windows x64 生成 target/release/zhifu.exe。Linux x64 在项目根目录构建 `docker build --target rust -t zhifu-research-build:local .`，使用 `docker create zhifu-research-build:local` 取得容器 ID，再用 `docker cp 容器ID:/usr/local/bin/zhifu artifacts/zhifu-linux` 提取 CLI 并清理该临时容器。将两个二进制置于上述路径，运行 `python scripts/package.py`。在 Windows 上运行 `python scripts/verify-release.py`，校验三份归档，在临时目录重复安装 Windows 包并验证本机服务，再用本地构建镜像断网验证 Linux 安装。

公开构建需清除编译时写入的开发机路径。在项目根目录的新 PowerShell 会话内构建 Windows CLI。

```powershell
$env:CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build/home$([char]31)--remap-path-prefix=$((Get-Location).Path)=/src"
cargo build --locked --release -p zhifu
```

打包前在 web 目录运行 `pnpm install --frozen-lockfile` 和 `pnpm run build`。保留已安装依赖，打包脚本按 Cargo 与 pnpm 的锁定版本收集第三方声明，需要 Rust 的 rust-docs 组件及两个目标的依赖源码。首次解析可能需要网络。打包会拒绝含本机构建目录或主目录的二进制文件。客户端归档附带 THIRD-PARTY-NOTICES.txt 和 RUST-LIBRARY.html。发布前核对两个编译工具链的标准库声明一致。

发行目录为 artifacts/release/research-02，包含 Windows ZIP、Linux tar.gz、服务器源码 tar.gz 和 SHA256SUMS。验证脚本核对包版本、[MIT 许可证](../LICENSE)、压缩包内容与校验值。两个客户端均带本机网页，语义模型另行安装。Linux CLI 适用于兼容 Debian bookworm 的 x86-64 glibc 系统。服务器包包括锁文件和 Docker 构建输入，无需手工复制 web/dist。源码包排除本地构建缓存、真实凭据、测试资料及验证日志。首次运行容器构建需要网络。
