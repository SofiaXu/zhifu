# 本地 CLI

[安装](../README.md) · [Agent 接入](agents.md) · [数据契约](architecture.md)

默认根目录为用户主目录下的 .zhifu。独立环境可通过 ZHIFU_HOME 或 `zhifu --home PATH` 指定空目录。该目录应仅当前用户有权访问。运行 `zhifu init` 初始化，重复执行不覆盖资料。成功输出 JSON，失败输出到标准错误并返回非零。用 `zhifu --help` 或子命令的 --help 查看参数。

## 采集与整理

```sh
zhifu project allow matrix ./matrix --include docs --include results --git
zhifu scan --project matrix
printf '%s' '块大小 32 未提速，输入规模 256，尚未定位原因。' | zhifu capture --project matrix --title '分块乘法实验' --event run-01
zhifu search --kind inbox
```

授权项目须与资料库相互独立。include 可重复，限定项目内相对路径。扫描跳过隐藏目录、密钥文件名和链接，只读取至多 1 MiB 的 UTF-8 md、txt、log、tex、csv、jsonl、rst 文件。Git 选项需要仓库根，首次读取最近 30 条提交 ID 和标题，之后基于上次提交更新。项目移除用 `zhifu project remove NAME`，不会删除已有证据。采集前按常见密钥和路径模式检查，仍应只选择需要保存的材料。附件内容不自动执行或解析。

单条录入支持 --file 文本和多个 --attach 路径。--binary NAME 从标准输入保存二进制数据。不同实验即使输出相同也应各自传入 --event 标识。读取返回的 source 和 inbox 后，遵循[整理 Skill](../skills/zhifu-organize/SKILL.md)向 `zhifu organize` 输入提案。先用 --dry-run 可预览。更新时必须传原 updated 和 id，旧来源自动保留，依赖者进入待复核列表。

## 常用操作

| 命令 | 作用 |
| --- | --- |
| `zhifu search 证明` | 全项目检索，可加 --project、--kind 和 --limit |
| `zhifu show ID`、`zhifu related ID` | 当前版本和双向关联 |
| `zhifu object SHA256` | 校验文件并返回本机路径 |
| `zhifu history ID`、`zhifu show ID --rev HASH` | Git 版本及当时的正文 |
| `zhifu delete ID`、`zhifu restore ID HASH` | 归档可变文档或追加恢复版本 |
| `zhifu maintain --topics` | 检查断链、缺失附件和待复核项，重建主题 |
| `zhifu reindex`、`zhifu doctor` | 重建索引及检查资料库 |

## 同机使用 WSL

在 Windows 完成默认安装后，在 Ubuntu 从同一个解压目录运行 `sh scripts/install.sh --wsl`。它建立 .zhifu 软链接和 zhifu 包装器，遇到已有异地资料库时停止。两端运行 doctor 的 home、head 应一致。桥接要求 WSL 互操作开启，Windows 原生进程独占所有 Git 与 SQLite 写入。路径参数使用独立的 --file PATH 等形式，附件可用标准输入。CLI 返回 Windows 文件路径，WSL 可通过 wslpath -u 转换。独立 Linux 主机使用原生发行包并按需启用[私人同步](sync.md)。
