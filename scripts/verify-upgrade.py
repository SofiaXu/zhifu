"""Check the two 0.1.0 builds against synthetic profiles. Never open a personal vault."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import zipfile

ROOT = Path(__file__).resolve().parents[1]
CURRENT = ROOT / "target/release" / ("zhifu.exe" if os.name == "nt" else "zhifu")


def command(program, home, args, data="", ok=True):
    p = subprocess.run([program, "--home", home, *args], cwd=ROOT, capture_output=True,
                       input=(data if isinstance(data,str) else json.dumps(data)).encode(), timeout=60)
    assert (p.returncode == 0) == ok, (args, p.stderr.decode(errors="replace"))
    if ok:
        return json.loads(p.stdout)


def trial(work, old, model):
    a = work / "A"
    rollback = work / "snapshot"
    cli = lambda *args, **kwargs: command(CURRENT, a, args, **kwargs)
    legacy = lambda *args, **kwargs: command(old, a, args, **kwargs)
    legacy("init")
    obj = work/"data.bin"
    obj.write_bytes(bytes(range(256)))
    old_id = legacy("capture","--title","实验材料","--project","alpha","--attach",obj,data="保留版本和附件")["source"]
    legacy("schedule","set","old","--when","weekly")
    old_head = legacy("doctor")["head"]
    info = cli("checkpoint","--to",rollback)
    assert info["head"] == old_head
    cli("checkpoint","--to",rollback,ok=False)
    cli("checkpoint","--to",a/"unsafe",ok=False)
    assert cli("schedule","list")["old"]["job"]["backend"] == "native"
    assert cli("doctor")["head"] == old_head
    r = command(old,rollback,["show",old_id])
    blob = command(old,rollback,["object",r["attachments"][0]["sha256"]])
    assert Path(blob["path"]).read_bytes() == obj.read_bytes()
    assert command(old,rollback,["doctor"])["head"] == old_head
    print("PASS baseline vault, Git HEAD, scheduled task, snapshot opened in previous CLI and attachment restored")
    record=dict(kind="experiment",project="alpha",title="分块矩阵乘法",summary="性能下降，缓存不足。",status="失败",run="01")
    trial = cli("research","add",data=record)
    assert trial["created"] and not cli("research","add",data=record)["created"]
    assert len(legacy("search","矩阵")) == 0
    assert cli("research","add",data=dict(record,run="02"))["created"]
    if model:
        shutil.copytree(model,a/"models/e5")
        assert cli("semantic","enable")["enabled"]
        cli("research","add",data=dict(record,run="03",title="其他材料",summary="试吃新鲜水果",status="实验支持"))
        recall=cli("recall","Matrix multiplication memory performance","--local-only")
        assert recall["semantic"]=="enabled" and recall["warnings"] and len(recall["items"]) == 2, recall
        assert all("矩阵" in t["title"] for t in recall["items"])
        cli("semantic","rebuild")
        (a/"models/e5/tokenizer.json").write_bytes(b"broken")
        fallback=cli("recall","矩阵","--local-only")
        assert fallback["semantic"]=="unavailable" and len(fallback["items"])==2
        cli("semantic","disable")
        print("PASS offline E5 cross-lingual recall, unrelated text filtered, altered tokenizer fallback")
    print("PASS ordinary note enumeration excludes research, distinct repetitions retained")
    cli("research","feedback",trial["id"],"failed",data="相同条件下仍然较慢。")
    a_mem=cli("research","add",data=dict(project="alpha",kind="memory",title="研究阶段",summary="仅评测阶段使用",params=dict(level="stage",stage="benchmark")))
    b_mem=cli("research","add",data=dict(project="beta",kind="memory",title="另一个项目",summary="BETA_SENTINEL",params=dict(level="personal")))
    assert not cli("recall","评测阶段","--project","alpha","--local-only")["items"]
    assert cli("recall","评测阶段","--project","alpha","--stage","benchmark","--local-only")["items"][0]["id"]==a_mem["id"]
    def tool(name,args):
        return {"method":"tools/call","params":{"name":"zhifu_"+name,"arguments":args}}
    calls = [{"method":"initialize","params":{"protocolVersion":"2025-11-25"}},{"method":"tools/list"},
             tool("recall",{"query":"矩阵"}),tool("read",{"id":trial["id"]}),tool("related",{"id":trial["id"]}),
             tool("handoff",{}),tool("read",{"id":b_mem["id"]}),tool("write",{}),tool("read",{"id":"../secrets"})]
    wire = "".join(json.dumps(dict(c,id=i,jsonrpc="2.0"))+"\n" for i,c in enumerate(calls))
    raw = subprocess.check_output([CURRENT,"--home",a,"mcp","--project","alpha"],input=wire.encode(),timeout=45)
    assert b"BETA_SENTINEL" not in raw
    results=[json.loads(line)["result"] for line in raw.splitlines()]
    assert len(results)==len(calls) and len(results[1]["tools"])==4
    assert all(not x["isError"] for x in results[2:6]) and all(x["isError"] for x in results[6:])
    print("PASS layered project context, stdio MCP read-only tools, project boundaries and handoff")
    d = work / "history"
    d.mkdir()
    cli("imports","allow","--project","alpha","--path",d,"--host","local")
    cli("schedule","set","new","--when","weekly","--agent","local","--project","alpha","--depth","history")
    assert "$zhifu-import" in cli("schedule","preview","new")["prompt"]
    cli("schedule","begin","new",ok=False)
    cli("schedule","bind","new","fixture")
    lease=cli("schedule","begin","new")
    cli("schedule","begin","new",ok=False)
    cli("schedule","finish","new",lease["token"],"--failed")
    assert cli("schedule","begin","new")["retry"]
    assert cli("doctor")["research_records"]>=5
    print("PASS native scheduling preview, host binding, mutual exclusion and failure compensation")
    (a/"state/format").write_text("999\n",encoding="ascii")
    cli("init",ok=False)
    assert (a/"state/format").read_text().strip()=="999"
    print("PASS unknown format rejected")


if __name__ == "__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--old",type=Path,help="path to a trusted original CLI")
    parser.add_argument("--model",type=Path,help="verified model files for optional offline integration")
    args=parser.parse_args()
    with TemporaryDirectory(dir=ROOT/"artifacts") as tmp:
        work=Path(tmp)
        previous=args.old
        if previous is None:
            previous=work/"previous.exe"
            with zipfile.ZipFile(ROOT/"artifacts/release/zhifu-0.1.0-windows-x64.zip") as archive:
                previous.write_bytes(archive.read("zhifu-0.1.0-windows-x64/bin/zhifu.exe"))
        trial(work,previous,args.model)
