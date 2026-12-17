---
name: zhifu-discover
description: 用户希望盘点旧会话、论文、项目代码、提交和实验资料时，在明确授权的本机目录建立历史清单并预览候选。此技能不向模型提交历史片段。
---

# 本机历史盘点

1. 先执行 `zhifu imports progress`。用户已指定项目时加 `--project NAME`。既有项目自动采集授权与历史授权分开，不能从当前目录、分支、聊天上下文或其他设备推断授权。
2. 首次只对用户选定的目录执行 `zhifu imports allow --project NAME --path DIR`。需要 Git 提交主题时按授权加 `--git`，需要该精确工作目录的 Codex 活动及归档会话时加 `--codex`。重复 `--exclude "pattern"` 排除目录或文件。不要把用户主目录、宿主配置目录或整个磁盘登记为资料源。
3. 用户明确选择独立本地分支时，使用单独的项目标签和 `--git --branch BRANCH`。该模式仅分析选中分支的提交与匿名变更统计，保留排除规则，不能切换分支或拉取远端。按来源核对使用 `zhifu imports locate --project NAME --id HASH`，不要代用户调用私有路径显示选项。
4. 对字段不同的对话导出，可以添加 `--map messages=rows --map text=payload.content --map role=speaker --map id=event_id --map time=timestamp`。按实际结构选择字段。相同项目在两机上使用同一标签、相同的相对文件布局和事件标识。独立实验在导出时保留各自的 run_id。
5. 根据用户给出的单轮预算执行 `zhifu imports budget --project NAME --items 20 --seconds 120 --bytes 16777216 --tokens 8192`。示例数字为默认值。执行一次 `zhifu imports discover --project NAME`，可用 `--budget N` 进一步降低本轮条数。后续调用自动续跑。达到本轮预算时停下，定时节奏交给 $zhifu-schedule。
6. 用 `zhifu imports preview --project NAME --limit 50 --offset 0` 核对类型、定位、指纹、状态和优先级。不要输出文件路径、原文或账号。标为 `metadata_only` 的超预算文件尚未取内容，不能据此判断内容相同。只在用户选择扩大预算后重新盘点。按用户选择执行 `zhifu imports select --project NAME --id ID --id ID --only`，或加 `--exclude` 排除选中候选。无额外筛选时保持自动排序。

返回项目、进度、过滤情况、下一次扫描能否继续及失败原因代码。遇到 Codex 接口不可用时保留本地结果，让用户选择授权导出目录或在兼容宿主上重试。禁止自行读取宿主状态库、凭据或其他会话。后续分析由 $zhifu-import 单独处理。
