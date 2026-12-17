---
name: zhifu-progress
description: 查询知府历史盘点、摘要和重点复盘进度，说明预算与阻塞，按用户要求暂停、继续、重试和撤销资料授权。
---

# 进度和预算

运行 `zhifu imports progress` 或 `zhifu imports progress --project NAME`。按项目列出 active、paused 或 revoked 状态，区分盘点是否完成、候选总数、待处理、处理中、已完成、失败和跳过。结合 scan_failures 及 last_error 说明无法解析的文件、超限资料或宿主连接问题。pending 为零不能单独证明全部资料已处理。

根据用户意图操作，完成后读取结果核对。

| 意图 | 命令 |
| --- | --- |
| 调整每轮处理预算 | `zhifu imports budget --project NAME --items N --seconds N --bytes N --tokens N` |
| 暂停并释放当前批次 | `zhifu imports pause --project NAME` |
| 允许继续领取 | `zhifu imports resume --project NAME` |
| 失败条目重新排队 | `zhifu imports retry --project NAME` |
| 停止给宿主提供节选 | `zhifu imports authorize --project NAME --off` |
| 撤销该项目历史访问 | `zhifu imports revoke --project NAME` |

预算可只传需要调整的项。estimated_tokens 是节选累计估算，不代表真实模型用量或金额。预算不足时不自行增加上限。需要续跑盘点用 $zhifu-discover，摘要用 $zhifu-import。调整执行频率或暂停宿主里的定时任务另用 $zhifu-schedule。撤销授权保留已写入的记录和本机清单，不删除历史或撤回此前已发送的内容。
