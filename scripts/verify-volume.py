"""Local-only synthetic backlog. No external services or model needed."""
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
CLI = ROOT / "target/release" / ("zhifu.exe" if os.name == "nt" else "zhifu")
SIZE = 2048


def trial(tmp):
    home = tmp / "test"
    sources = tmp / "archive"
    sources.mkdir()
    for page in range(8):
        with (sources / f"export-{page}.jsonl").open("w", encoding="utf8") as f:
            for n in range(SIZE//8):
                f.write(json.dumps(dict(role="user", id=f"e-{page}-{n}",
                                        text=f"试验 {page}-{n} 只有在增大输入时才会复现缓存失败，检查条件。"))+"\n")

    def cli(*args, data=None):
        result = subprocess.check_output([CLI, "--home", home, *args],
                                         input=json.dumps(data).encode(), timeout=90)
        return json.loads(result)

    cli("init")
    scope = ["--project","fixture"]
    cli("imports","allow",*scope,"--path",sources)
    cli("imports","budget",*scope,"--items","300","--tokens","5000")
    for step in range(10):
        state=cli("imports","discover",*scope)["projects"][0]
        assert state["total"] <= 300*(step+1)
        if state["scan_complete"]:
            break
    assert state["total"]==state["pending"]==SIZE and step==6, state
    print("PASS",SIZE,"entries in",step+1,"bounded scans",flush=True)
    cli("imports","authorize",*scope,"--host","fixture")
    sample=cli("imports","batch",*scope,"--host","fixture","--limit","20")
    assert len(sample["items"])==20 and sample["estimated_tokens"]<=5000
    request=dict(batch=sample["batch"], items=[
        dict(id=x["id"],kind="experiment",title="大输入复测",summary="大规模下存在潜在容量问题，需要进一步测量。")
        for x in sample["items"]])
    first=cli("imports","submit",data=request)
    assert cli("imports","submit",data=request)==first and first["created"]==20
    state=cli("imports","discover",*scope)["projects"][0]
    assert state["total"]==SIZE and state["done"]==20 and state["unchanged_files"]==8
    assert state["pending"]==SIZE-20
    (sources/"later.jsonl").write_text(json.dumps(dict(id="new",text="加入了一次新的独立实验。"))+"\n")
    state=cli("imports","discover",*scope)["projects"][0]
    assert state["pending"]==SIZE-19 and state["total"]==SIZE+1
    print("PASS 20-item agent batch, replay, eight unchanged files skipped, one increment",flush=True)


if __name__=="__main__":
    with TemporaryDirectory(dir=ROOT/"artifacts") as work:
        trial(Path(work))
