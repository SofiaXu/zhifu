# Agent 接入和定时整理

[文档索引](README.md) · [本地 CLI](local.md)

安装脚本将 Skills 放入用户 .agents/skills。其他遵循 [Agent Skills 规范](https://agentskills.io/specification) 的宿主可将整个技能目录复制到其发现路径。工作流共享 CLI 的 UTF-8 JSON 输入输出。宿主负责推理、工具授权和日历。

| Skill | 调用时机 |
| --- | --- |
| [zhifu-setup](../skills/zhifu-setup/SKILL.md) | 初始化、授权项目、配置采集 |
| [zhifu-capture](../skills/zhifu-capture/SKILL.md) | 提取可复现的实验和文献证据 |
| [zhifu-recall](../skills/zhifu-recall/SKILL.md) | 在新任务中按需检索与复用 |
| [zhifu-organize](../skills/zhifu-organize/SKILL.md) | 整理、纠错、合并和拆分 |
| [zhifu-maintain](../skills/zhifu-maintain/SKILL.md) | 巡检断链、冲突、过期与缺失 |
| [zhifu-schedule](../skills/zhifu-schedule/SKILL.md) | 管理宿主定时任务 |
| [zhifu-sync](../skills/zhifu-sync/SKILL.md) | 私人备份及恢复 |
| [zhifu-share](../skills/zhifu-share/SKILL.md) | 团队投稿和问答 |
| [zhifu-admin](../skills/zhifu-admin/SKILL.md) | 管理员登录后控制自建服务 |
| [zhifu-discover](../skills/zhifu-discover/SKILL.md) | 盘点本机历史来源、预览与排除 |
| [zhifu-import](../skills/zhifu-import/SKILL.md) | 授权宿主分批摘要及深读 |
| [zhifu-progress](../skills/zhifu-progress/SKILL.md) | 预算、进度、断点及失败重试 |
| [zhifu-reconstruct](../skills/zhifu-reconstruct/SKILL.md) | 重建实验时间线、反例及纠错关系 |
| [zhifu-consolidate](../skills/zhifu-consolidate/SKILL.md) | 汇合不同设备的私人摘要 |
| [zhifu-research](../skills/zhifu-research/SKILL.md) | 适用条件、研究路线和机会发现 |
| [zhifu-reproduce](../skills/zhifu-reproduce/SKILL.md) | 运行已授权配方，核对实验或 Lean 输出 |
| [zhifu-handoff](../skills/zhifu-handoff/SKILL.md) | 按项目范围跨 Agent 交接 |

技能清单统一由 skills/manifest.json 维护。新增技能时同步入口、清单和对应 CLI 测试，发布脚本会校验实际目录。

## Codex

在用户决定开启会话采集后运行 `zhifu hooks-config`，将返回的 hooks 按事件合并到 Codex 用户目录下的 hooks.json。避免重复注册或覆盖别的命令。通过 /hooks 审阅、信任，重启会话。参见[官方 Hooks 文档](https://learn.chatgpt.com/docs/hooks)。不支持 Hooks 的宿主用主动投递和定时 scan。

SessionStart 只在已授权项目注入检索提醒。Stop 接收最终答复，排除递归停止事件、含 ZHIFU_JOB 的消息、敏感内容和过短消息，合格材料留在收件箱。不会读取整份会话。敏感模式只能拦截部分情况，授权时应排除机密项目。手工执行任务可设置 ZHIFU_MAINTENANCE=1 禁止自采集。

额外选择 `zhifu hooks-config --recall` 时，建议配置还包含 [UserPromptSubmit](https://learn.chatgpt.com/docs/hooks)。本机仅在已授权项目匹配前 320 个提示字符，不将查询发给团队服务，不记录提示。返回给宿主的上下文仅含匹配记录 ID、失败及复核提示，不含正文。无需 Stop 采集时只安装该事件。其他宿主可主动使用 $zhifu-recall 或按项目限制的[只读 MCP](research.md#只读-mcp)。

## 调度

优先使用当前宿主内置的持久任务。创建或修改配置后，先预览，再把 prompt 和日历交给宿主，读回 ID 后绑定。单库同时只允许一个整理任务持有租约，异常退出由超时释放。失败不标记成功，剩余材料下次重试。时间预算由执行 Agent 遵守，租约过期后新任务可接管。

```sh
zhifu schedule set nightly --when "每天 21:00" --timezone Asia/Hong_Kong --project matrix --depth incremental
zhifu schedule preview nightly
zhifu schedule list
```

对于[已授权的历史项目](imports.md)，例如允许 codex 分析 matrix，可配置下列任务。

```sh
zhifu schedule set archive --agent codex --project matrix --depth history --when "每天 21:00" --limit 20 --minutes 30
zhifu schedule preview archive
```

在宿主创建任务并读回真实标识之后执行 `zhifu schedule bind archive HOST_ID`。history 盘点并处理一批待归纳材料，deep 处理一批高价值材料。来源预算和任务限制同时生效，模型实际耗时和费用仍依赖宿主的执行控制。consolidate 做私人融合，只有同时指定 --sync 且项目已通过 exchange 授权时才进行摘要交换。opportunities 检查研究机会。reproduce 要求 --recipe NAME 和已批准的配方。跨机各自续扫本地来源，可指定一台机器主做融合，另一台拉取结果。相同内容由服务端按 ID 去重，不同判断保留供复核。

本地 Codex 任务需机器和应用可用，选择本地运行且能访问资料库的专用目录。通过 Skill 操作宿主的创建、修改、暂停、恢复、取消工具，并同步本地状态。详见 [Codex 定时任务](https://learn.chatgpt.com/docs/automations)和 [Claude Code Desktop 本地调度](https://code.claude.com/docs/en/desktop-scheduled-tasks)。这些能力依赖宿主提供的工具与权限。

## 系统后备方式

只有明确选择才启用。需已有可非交互运行的 codex CLI、默认资料库路径及正确的本机时间。使用最小必要权限，先检查运行目录和沙箱能否写入资料库、读取授权项目及访问已配置的服务器。无足够权限时记录失败，保留未处理材料。

- Windows 以 --backend windows 保存。执行 `./scripts/schedule.ps1 -Name nightly -At 21:00` 创建当前用户的每日任务，时间按 Windows 本地时区。-Action 支持 Run、Pause、Resume、Remove。不要移动已注册的脚本。
- Linux 以 --backend systemd 保存。需 Python 3 和可用的用户级 systemd，执行 `sh scripts/schedule.sh nightly register '*-*-* 21:00:00 Asia/Hong_Kong'`。管理动作为 run、pause、resume、remove。用户服务能否在登出后运行取决于主机策略。
- 两种脚本均启动 Codex CLI，系统触发时间由脚本的时间参数决定，须和预览配置一致。其他 Agent 通过宿主的原生接口调用同一整理 Skill。

## 维护 Skill

保持 name 与目录一致，描述用于准确发现。复杂校验与写操作进入 Rust，技能负责判断、来源和目标边界。修改后校验元数据并在独立空库试用。宿主任务、真实模型和本地模拟分别验证。
