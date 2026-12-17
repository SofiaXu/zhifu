---
name: zhifu-setup
description: 初始化知府，配置 Windows 与 WSL 共享、项目采集授权、Codex Hooks 和健康检查。
---

# 初始化知府

先用 `zhifu --version` 和 `git --version` 确认可执行程序。未安装时使用发行包内的安装脚本。运行 `zhifu init` 初始化当前用户资料库，再用 `zhifu doctor` 核对根目录和索引。只在使用者指定时设置 ZHIFU_HOME。该目录专用于知识数据，不能指向现有项目或用户主目录。

- Windows 和 WSL 共用 Windows 版。WSL 执行包内 `sh scripts/install.sh --wsl`。两边 doctor 的 home 和 head 应一致。互操作异常时修复桥接，禁止在挂载目录启动第二个原生写入器。
- 只注册用户授权的项目。用 `zhifu project allow NAME ROOT --include docs --include results --git` 选择实际允许读取的相对文件或目录。可省略全部 include 和 git，仅允许会话采集。项目须与知识库目录分开。用 `project list` 核对，`project remove NAME` 撤销。更新授权时提供完整清单。
- 用户希望自动采集时运行 `zhifu hooks-config` 生成建议，在 Codex 用户 hooks.json 中按事件合并，不覆盖已有条目。提示用户通过 /hooks 检查和信任实际命令，不绕过信任。未支持 Hooks 的客户端使用采集 Skill 和指定目录扫描。
- 共享、私人同步、调度分别配置。默认不自动开通。
- 两台电脑已有大量历史时，分别用 $zhifu-discover 注册用户指定的根目录及排除项，通过 $zhifu-progress 预览。宿主分析、私人摘要交换和团队投稿均需要独立许可。原始会话只留在本机。
- 已有库升级前用新版程序 `zhifu checkpoint --to NEW_DIR` 在受保护的本地新目录验证快照。可用 `zhifu serve` 短时打开本机网页，入口链接只供本机使用，不在对话中复述令牌。
- 如果用户选择每轮提示前的主动匹配，使用 `zhifu hooks-config --recall` 并只安装已授权的事件。UserPromptSubmit 在本机搜索并返回候选 ID 和预警数。不要同时开启未经授权的 Stop 采集。
