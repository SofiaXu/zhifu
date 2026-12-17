---
name: zhifu-maintain
description: 巡检知府知识库，查找断链、证据缺失、重复主题、过期结论、矛盾和附件损坏。
---

# 知识巡检

运行 `zhifu maintain` 查看 issues、review 和附件情况。索引丢失或外部手改正文后用 `zhifu reindex`。损坏附件先从已授权备份恢复，禁止按猜测重建原始材料。

用 `zhifu related ID` 反查下游，检索同标签、同概念不同名称及互相反驳的文章。检查证据日期、条件和版本。保留负面结果。用 $zhifu-organize 的 JSON 契约修订并保留历史。对缺证据的结论标记待验证。主题重建使用 `zhifu maintain --topics`，重复运行应无变化。

需要撤销时用 `zhifu history ID` 和 `zhifu show ID --rev HASH` 确认历史，再用 `zhifu restore ID HASH` 追加恢复版本。禁止自动清除来源、重置 Git 或删除未备份附件。
