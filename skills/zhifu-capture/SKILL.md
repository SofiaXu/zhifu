---
name: zhifu-capture
description: 在研究、证明、算法优化、阅读论文或排错产生可复用结果时，把来源和失败实验保存到知府。
---

# 采集证据

首次使用且尚无资料库或项目授权时，先用 $zhifu-setup 建库并限定采集范围。

在已授权项目工作，或用户明确投递资料时处理。先查 `zhifu project list` 及相近记录。不要抓取历史对话、凭据、环境变量或无关项目。

将简短、可验证的原始材料以 UTF-8 输入 `zhifu capture --title TITLE --project NAME --tag TAG`。也可用 `--file FILE` 或多次 `--attach PATH`。WSL 的二进制流用 `zhifu capture --title TITLE --binary NAME < FILE`。主动采集目录用 `zhifu scan --project NAME`。对独立实验使用 `--event RUN_ID`，同次重试沿用相同 ID。

- 论文记录作者、题名、版本、页码、假设、步骤、复杂度和本地改动。
- 证明保留前提、依赖引理、关键推导和缺口，标明反例适用范围。
- 实验逐次记录代码版本、硬件环境、参数、基准、指标、日志及结果。区分未提速、运行错误和推测原因。
- 开发记录复现方法、触发条件、决策、替代方案和验证结果。

敏感材料先去除秘密及个人路径。附件只接受用户指定的必要文件。命令返回 source 和 inbox ID。若任务已有充分上下文，继续调用 $zhifu-organize 整理。
