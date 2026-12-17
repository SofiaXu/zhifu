# 自动复现与 Lean 检查

[文档索引](README.md) · [研究记录](research.md) · [定时任务](agents.md)

复现实验需要本机 Linux 容器运行环境和所有者预先准备、检查的本地镜像。禁止根据论文、会话或导入记录直接执行命令。审核配方时同时核对输入、镜像内容、网络、成功判据和资源上限。只有所有者明确授权后才允许添加或替换配方。容器隔离仍依赖可信主机、镜像和容器运行时。

## 一次授权

在知识库外准备 trial.json。输入按该文件所在目录解析，仅支持普通相对文件，不跟随符号链接，最多 1024 个输入，总计 1 GiB。逐个列出脚本及依赖数据。

```json
{
  "project":"matrix",
  "image":"lab:reviewed",
  "inputs":["trial.py","cases.csv"],
  "command":["python","trial.py"],
  "expect":"CHECK PASSED",
  "minutes":5,
  "cpus":1,
  "memory_mib":1024
}
```

```sh
zhifu reproduce approve benchmark --file ./trial.json
zhifu reproduce list
zhifu reproduce run benchmark
zhifu reproduce revoke benchmark
```

记录配方字节摘要、镜像 ID 和全部输入的 SHA-256。任何一项变化均中止自动执行，须重新审核。撤销阻止后续运行，已经启动的进程仍受原预算限制。默认 1 CPU、512 MiB、1 分钟，最多 16 CPU、32768 MiB、120 分钟。可用 seconds 再缩短时限。配方无隐式 shell，命令数组首项为可执行程序。零退出码为基础条件，填写 expect 时还需标准输出包含该非空文字。

执行使用[无外网容器](https://docs.docker.com/engine/network/drivers/none/)，禁用提权和 Linux capabilities，采用非特权用户、只读根和只读输入副本、64 MiB 临时目录、128 个进程上限及[资源配额](https://docs.docker.com/engine/containers/resource_constraints/)。容器中工作目录为 /input，临时结果可写入 /tmp。只收集 stdout 和 stderr 各前 512 KiB。请把测量结果和成功判据输出到 stdout。正式运行不拉镜像。进程意外中止时，应检查残留 zhifu- 前缀的容器并核对运行 ID，该配方下次启动会尝试清理上次遗留的实例。

## Lean

使用已准备好 Lean 工具链及依赖的镜像。以下配方在读取指定输入后追加 [公理依赖检查](https://lean-lang.org/doc/reference/latest/Axioms)，再运行 lean。指定名称需与实际声明一致。

```json
{"project":"proof","image":"lean-lab:reviewed","inputs":["Proof.lean"],"lean":{"file":"Proof.lean","theorem":"small","allow_axioms":[]}}
```

可用 `theorem small : 1+1=2 := rfl` 试跑。若允许特定公理，须将其完整名称列入 allow_axioms。sorryAx 永远不接受。unknown 表示证明含占位、存在未授权公理、无法识别检查结果或输出超限。passed 只表示指定配方及其判据通过，不自动将知识提升为已证明。failed 表示运行或判据失败，timeout 表示超时，unavailable 表示运行环境不可用。

每次运行生成独立的 verification 记录，关联配方和镜像摘要。原始输出与授权快照在 local/verification/runs/运行ID 下，仅供本机核对。通过 $zhifu-reconstruct 引用结果并修订研究结论。
