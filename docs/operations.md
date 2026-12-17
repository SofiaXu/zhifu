# 部署与运维

[文档索引](README.md) · [服务权限和模型](server.md) · [网页操作](web.md)

## 在单台 Linux 主机部署

需要 Docker Engine、Compose v2 或更新版本、OpenSSL 和足够的持久磁盘。从服务器源码包根目录执行。构建时下载 Rust、Node 依赖和镜像。生产容器以非特权用户运行，应用文件系统只读，数据库使用独立持久卷。

```sh
sh scripts/configure.sh
docker compose config -q
docker compose up -d --build --wait
curl -fsS http://127.0.0.1:8080/health
```

configure.sh 仅在没有 .env 时生成随机密码。首次启动前保存管理员密码并根据需要配置模型。首次账号为 admin。在初始账号建立之后可以移除环境中的 ZHIFU_ADMIN_PASSWORD 并重建 app 容器。修改该值不会修改数据库内已有密码。

| 环境变量 | 用途 |
| --- | --- |
| POSTGRES_PASSWORD | 必需。使用生成的十六进制值，首次创建卷后保持一致 |
| ZHIFU_ADMIN_PASSWORD | 首次启动使用，至少 12 字符 |
| ZHIFU_BIND | 默认 127.0.0.1:8080。仅向主机回环提供 HTTP |
| DEEPSEEK_API_KEY | 服务端密钥。留空可离线部署，公共整理等待接入 |
| DEEPSEEK_BASE_URL | 默认 https://api.deepseek.com，服务自动追加 /responses |

从本机打开 [网页](http://127.0.0.1:8080)，在管理面板生成单次邀请。其他设备通过可信 HTTPS 反向代理访问，代理指向主机回环端口，保留 Authorization，禁止缓存 API、记录请求体和令牌，配置足够的上传及问答超时。数据库不对外映射端口。不要把 .env 交给普通成员。更改模型配置后通过 `docker compose up -d app` 应用，必要时恢复队列。

## 监测和故障

用 `docker compose ps` 与 /health 检查进程和数据库，用管理员 Skill 或网页核对失败、积压、模型用量和配额。异常时先暂停队列，查看错误类别，修复密钥、余额、网络或证据，再有限重试。未配置模型时可检索已发布记录。日志和外部告警只保留必要的状态信息。

## 快照和恢复

在部署目录运行 `sh scripts/backup.sh /mnt/backup/zhifu`。pg_dump 使用同一数据库快照，包含用户、私人历史、去重附件分块、公共记录、任务及审计。备份含私人明文及账号数据，需要受控的加密存储和离机副本。命令输出快照目录，包含 database.dump 和 SHA256SUMS。额外安全保管部署版本和 .env，备份脚本不复制密钥。定期核对恢复，不将同一磁盘上的副本视为灾备。

在独立主机或不同的 Compose 项目恢复。先配置新的 .env，避免端口冲突。恢复脚本验证校验值并要求应用停止、数据库为空，使用事务导入。不要在运行中的实例覆盖数据。恢复出的会话可能仍有效，按需撤销。

```sh
export COMPOSE_PROJECT_NAME=zhifu-restore
sh scripts/restore.sh /mnt/backup/zhifu/实际快照目录
docker compose up -d --build --wait
```

恢复演练时保持模型密钥为空，避免重放外部调用。检查健康接口、登录、已知附件校验值、版本和权限。切换流量前保留旧实例和原始快照。

## 升级

先做快照，再将新版源码与既有 .env、Compose 项目名对应，执行 `docker compose up -d --build --wait`。SQLx 启动时运行迁移。迁移失败时先保护原卷，在独立项目用原版本和升级前快照复原。不要执行带删除卷选项的下线操作。
