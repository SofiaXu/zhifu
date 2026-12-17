---
name: zhifu-sync
description: 登录自建知府，配置私人备份、双向同步、附件传输阈值、历史恢复或迁移新设备。
---

# 私人同步

先运行 `zhifu sync status` 确认账户和目标。只对用户选定的可信服务执行 `zhifu sync login --server URL --username NAME`。密码由用户在终端隐藏输入，自动化仅从获授权的安全凭据源管道传给 `--password-stdin`。不要将秘密写进提示、参数或日志。

- `zhifu sync run [--project NAME]` 增量双向同步，首次使用空资料库可恢复当前版本。断线重试相同命令。保留冲突副本并报告，禁止按时间覆盖。
- `zhifu sync set-limit --mib 64 [--project NAME]` 设置每个附件的自动传输阈值，超限保留引用。检查跳过、损坏和缺失对象，区分文本成功和附件完整。
- `zhifu sync history ID` 查看已同步版本，`zhifu sync restore ID --revision N` 恢复为独立记录。用 `zhifu sync recover --to EMPTY_DIR` 做独立恢复。核对索引和附件后才报告完整恢复。
- `zhifu sync logout` 撤销登录。私人同步不会授权团队投稿。
- 历史导入和复验产生的脱敏摘要独立使用 `zhifu exchange status` 和 $zhifu-consolidate。普通 sync 不传这些记录。换机恢复先恢复笔记，再单独授权相同项目的摘要交换。原始会话和本机证据仍保存在源设备。
