# 研究记录、统一检索与交接

[文档索引](README.md) · [历史导入](imports.md) · [私人同步](sync.md) · [复现实验](reproduction.md)

## 两台电脑的首次整理

1. 在 A 和 B 各自安装并初始化一个本地库。Windows 和同机 WSL 共用一份。每台机器分别授权历史根目录和排除范围。给同一项目选择相同的逻辑名，例如 matrix。
2. 用 $zhifu-discover 做首轮只读盘点。检查预览和预算后再授权选定宿主，让 $zhifu-import 分批归纳。高价值材料可以深读。不要把原始会话当作普通 capture 材料或附件。
3. 如需汇合，先在两机登录同一可信自建实例。分别明确授权 `zhifu exchange allow --project matrix`，再运行 `zhifu exchange run --project matrix`。A、B、A 各执行一次能让离线积累的两批资料在双方可见。自动运行依赖宿主调度。授权后该项目的研究摘要、条件、记忆、反馈与证据标识均可进入私人区，管理员应用接口和公共整理模型无权访问。
4. 在一端让 $zhifu-consolidate 和 $zhifu-reconstruct 根据关联图谱写入新的知识，按需继续同步。其他项目用 $zhifu-recall 跨项目召回。原文位置仅由来源机器的本地清单解析。另一台机器缺少原文时保留来源指纹，不捏造引文。

## 研究文档

与旧版笔记的 UUID 区分，Record 使用完整内容的 SHA-256 作为 ID。`vault/research/ID.md` 的 YAML 头采用 JSON 流式写法，正文是归纳后的 Markdown。每次变更追加新文档和 Git 提交。相同数据重复写入返回原 ID 及 `created=false`。修改一个字段会形成独立版本，旧结论通过显式关系保留。同步只传完整的脱敏投影，服务端重算 ID。

`zhifu research add` 从标准输入接收一条 JSON。加 `--dry-run` 可在写入前检查。实验示例：

```json
{
  "kind": "experiment",
  "project": "matrix",
  "title": "增大分块后性能下降",
  "summary": "缓存未命中率上升。需要控制线程数后复验归因。",
  "observed": "2026-10-01T12:00:00+08:00",
  "run": "bench-103",
  "conditions": "相同输入规模和线程数",
  "params": {"block": "128"},
  "tags": ["缓存", "分块"],
  "status": "失败"
}
```

- 格式版本 schema 为 1。手工录入默认从摘要推导 fingerprint，从项目、标题、类型、运行和关系推导 origin。历史导入使用来源指纹和事件 ID。可填 repo 仓库摘要、commit 提交号、locator 页码或行号。observed 优先用含时区的时间，未知留空。
- kind 支持 evidence、experiment、decision、claim、route、paper、feedback、memory、opportunity、handoff 和 verification。标题、项目、摘要必填，实验还需 run。params 仅允许字符串值。摘要上限 8192 字节，整个投影最多 32768 字节。不要保存账户名、路径、凭据和会话原文。规则过滤无法识别一切敏感信息。
- 通过 CLI 追加派生结论、论文笔记、决策、研究路线和机会时，links 至少引用一条已有记录。每条关系为 `{"rel":"来源","target":"完整记录ID"}`。例如纠正某一结论时同时引用新证据，使用「纠正」指向旧结论。旧结论及依赖项进入 review。修正记录本身独立标注新状态。回退时追加新的判断，指向被替代的记录及保留的原始证据。
- `zhifu research overview [--project NAME]` 输出按观察时间排列的记录、双向可读的边、待复核和被替代的 ID、缺失链接及机会候选。`reconstruct` 和 `consolidate` 是同一确定性视图的别名，归纳、取舍与新增关系由用户侧 Skill 完成。`zhifu research show ID` 查看单条。
- 图谱按同源、同内容、同仓库、同提交、同参数和运行候选关联。相同输出始终允许多次运行。相同运行标识出现不一致的参数、条件或结果时按争议处理。时间缺失时的排序不代表因果。不得以主题相似代替论证。
- `zhifu research feedback ID adopted` 从标准输入接收实际复用结果。也支持 failed、improved、inapplicable。反馈只调整权重，失败实验及反例不因评分下降被丢弃。

## 召回与记忆

`zhifu recall "矩阵缓存" --limit 6` 将本机全文、短词、语义相似度、证据状态、复用反馈和匹配项间的两跳关联综合排序。查看 warnings、review、superseded 和 similarity。结果带 space，分别对应 local 笔记、research 研究记录和 team 已发布资料。`--tag`、`--project` 限定结果，`--local-only` 禁止访问团队服务。旧版 `search` 保持本地笔记检索行为。

登录后仅获取 [团队授权索引](sync.md)，用户输入留在本机。默认本次命令结束后释放团队索引。显式允许后才能持久化缓存，例如 `zhifu exchange cache --hours 12`。过期或撤权时停止使用。断网期间无法即时接到撤稿，期限不超过个人授权、服务器策略与登录有效期的共同上限。网络不可用且无有效缓存时查看 team_error。主动团队问答仍由用户单独发起。

通过 kind 为 memory 的研究记录维护记忆。params.level 可为 personal、project、stage、task。后两种分别指定 params.stage 或 params.task，召回时传同名 `--stage` 或 `--task`。个人记忆可跨项目使用，交接严格按项目过滤。`zhifu research handoff --project matrix --limit 6` 按目标、记忆、进度、失败、结论、待复核和下一步输出带证据的私人交接摘要，limit 限定每组条数。

## 可选本机语义检索

采用 [multilingual-e5-small](https://huggingface.co/intfloat/multilingual-e5-small) 的 384 维量化 ONNX 模型。基础 CLI 不依赖 Python。启用时在可执行程序 PATH 上准备 Python 3.11 或更新版本，Windows 命令名为 python，Linux 为 python3。建议使用独立虚拟环境。

```sh
python -m pip install numpy tokenizers onnxruntime
zhifu semantic install
zhifu semantic status
zhifu recall "matrix multiplication performance"
```

仅 install 需要联网下载模型及分词器，合计约 135 MB。加载前校验固定版本和两个文件的 SHA-256。离线机器可复制可信安装的 models/e5 后用 `zhifu semantic enable`。文档向量缓存于 index/semantic.sqlite，团队向量与提问不写入此缓存。`semantic rebuild` 清空派生向量，下一次查询按需计算。`semantic disable` 停用推理。缺少依赖、校验失败或推理错误时保留关键词结果，semantic 显示 unavailable。首次编码开销随文档数增加，默认取每篇标题与开头的有限文本。相似性仅供召回。

## 只读 MCP

本机受信任的 Agent 可将程序设为 zhifu，参数为 `["mcp","--project","matrix"]`。需要独立数据目录时在 mcp 前传 `--home`。客户端必须有权读取该项目的私有知识。按照 [MCP 2025-11-25 工具规范](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) 使用逐行 JSON-RPC。工具为 zhifu_recall（query）、zhifu_read 和 zhifu_related（id）、zhifu_handoff（无参数）。服务不提供写入、文件浏览、Shell 或远程索引接口，不得接到团队公共模型。
