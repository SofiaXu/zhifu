---
name: zhifu-schedule
description: 按用户偏好为知府设置、试跑、更新、查看、暂停、恢复或取消 Agent 定时整理。优先使用当前 Harness 内置定时。
---

# 配置定时整理

首次配置时先用 $zhifu-setup 检查资料库和项目授权。

先确定用户想要的执行 Agent、运行环境、时区与频率、授权项目、模型、整理深度、时间及条数预算、摘要通知，以及是否同步或投稿。允许继承宿主默认模型。未指定时建议增量、20 条、30 分钟、仅报告异常，默认不联网。频率或采集范围不明确时问一次，不擅自增加。

1. 查 `zhifu schedule list` 和宿主当前任务，避免双端重复。用 `zhifu schedule set NAME --when "每天 21:00" --timezone Asia/Hong_Kong --project NAME --agent codex --backend native --depth incremental --minutes 30 --limit 20 --notify errors` 保存真实配置。可选 `--model MODEL`，depth 可为 review 或 merge，notify 可为 summary 或 silent。仅经授权传 `--sync` 或 `--share`。修改时传完整配置，保留原 host ID。
2. 用 `zhifu schedule preview NAME` 查看选材和 prompt。试跑时在本地会话演练搜索和 organize --dry-run，不开启实际任务。**set 只保存定义**。用户要求启用时，用当前宿主原生工具创建或更新一项可访问本地资料的定时任务，逐字传递返回的 prompt，明确调用 $zhifu-organize。执行目录选择专用资料库根，避开被采集项目。按选定时区把频率映射成宿主的日历规则，核对模型、下次运行时间和运行环境。
3. Codex 桌面用本地项目的 scheduled automation，避免云端或隔离工作树。Claude Code Desktop 使用仅在本机运行的 scheduled task。其他宿主按其原生持久调度接口适配。需要应用常开时告知用户。仅有会话内循环时说明生命周期。缺少内置调度且用户选择替代方案时，使用发行包 scripts/schedule.ps1 或 scripts/schedule.sh 调用本机 Codex CLI，backend 为 windows 或 systemd。
4. 从宿主读回任务 ID，执行 `zhifu schedule bind NAME HOST_ID`。没有成功创建或核验时明确报告未绑定。不要编辑宿主私有数据库。暂停、恢复、取消同时处理宿主和 `zhifu schedule pause|resume|cancel NAME`，先暂停本地再移除宿主，取消保留历史知识。修改既有任务优先复用原 ID。
5. 任务内部用 begin 和 finish 处理互斥与失败。失败材料保持待整理，下次重试。不要在宿主外另设重复触发器。

额外深度使用同一套 set、preview、bind 和租约流程。宿主必须使用 preview 返回的实际 prompt，按 depth 调用对应技能，禁止让任务修改自身授权。

- history 或 deep 指定一个已授权的 imports 项目和一致的 agent。先核对 `zhifu imports progress --project NAME`，只在用户同意时通过 imports budget 设置每批 items、seconds、bytes、tokens。history 用 $zhifu-discover 续扫，再由 $zhifu-import 领取一批。deep 仅对高价值材料领取一批深读。上一批失败时先用 $zhifu-progress 处理重试。
- consolidate 调用 $zhifu-consolidate 和 $zhifu-reconstruct。只有任务允许 sync 且账户已授权时才运行 exchange。opportunities 使用 $zhifu-research 检查未决问题。
- reproduce 必须传 --recipe NAME，只允许 $zhifu-reproduce 运行指定的已批准配方一次。任何更改都需要所有者重新授权。
- 未获租约或到达 deadline 时停止领取。用量无法实测时报告估算。履行通知偏好，禁止在通知中粘贴原文。
