"""Run on Windows with Ubuntu in WSL. Uses a disposable profile for both installers."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import subprocess
import tempfile
import os

ROOT = Path(__file__).resolve().parents[1]
WSL = ["wsl.exe", "-d", os.environ.get("ZHIFU_WSL_DISTRO", "Ubuntu"), "--exec"]


def command(args, data=b""):
    p = subprocess.run(args, cwd=ROOT, input=data, check=True, stdout=subprocess.PIPE)
    return p.stdout.decode("utf-8").strip()


def main():
    out = ROOT / "artifacts"
    out.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out, prefix="bridge-") as work:
        win = Path(work) / "Windows home"
        lin = Path(work) / "Linux"
        lin.mkdir()
        bin_dir = win / ".local/bin"
        data = win / ".zhifu"
        command(["pwsh.exe", "-NoProfile", "-File", "scripts/install.ps1",
                 "-BinDir", bin_dir, "-SkillsDir", win / "skills", "-DataDir", data])
        home = command(WSL + ["wslpath", "-u", str(lin)])
        wroot = command(WSL + ["wslpath", "-u", str(win)])
        env = WSL + ["env", "HOME="+home, "ZHIFU_WINDOWS_HOME="+wroot]
        command(env + ["sh", "scripts/install.sh", "--wsl"])
        native = [bin_dir / "zhifu.exe", "--home", data]
        bridge = env + [home + "/.local/bin/zhifu"]
        assert json.loads(command(native + ["doctor"]))["head"] == json.loads(command(bridge + ["doctor"]))["head"]

        def capture(i):
            cli = native if i % 2 == 0 else bridge
            data = f"数学证明和失败实验 #{i} · λ".encode()
            return json.loads(command(cli + ["capture", "--title", f"第 {i} 次"], data))

        with ThreadPoolExecutor(max_workers=6) as pool:
            ids = [item["source"] for item in pool.map(capture, range(16))]
        assert len(set(ids)) == len(ids) == 16
        command(bridge + ["reindex"])
        for cli in [native, bridge]:
            notes = json.loads(command(cli + ["search", "证明", "--kind", "source"]))
            assert {n["id"] for n in notes} == set(ids)
        source = Path(work) / "研究资料 with spaces"
        source.mkdir()
        (source / "results.md").write_text("回归测试下，增大计算规模后发现吞吐量下降。", encoding="utf8")
        path = command(WSL + ["wslpath", "-u", str(source)])
        command(bridge + ["imports", "allow", "--project", "trial", "--path", path])
        command(native + ["imports", "discover", "--project", "trial"])
        assert json.loads(command(bridge + ["imports", "progress"]))["pending"] == 1
        def append_run(i):
            payload = dict(project="trial",kind="experiment",title="计算吞吐量",status="失败",
                           summary="同条件重复实验，结果一致。",run=str(i))
            return json.loads(command((native if i%2 else bridge)+["research","add"],json.dumps(payload).encode()))
        with ThreadPoolExecutor(max_workers=4) as pool:
            runs = list(pool.map(append_run, [0,1,2,3,1,2]))
        assert len({r["id"] for r in runs}) == 4 and sum(r["created"] for r in runs) == 4
        assert json.loads(command(bridge + ["research","overview"]))["counts"]["experiments"] == 4
        binary = b"\x00\x01\xfe\xff\n" * 1000
        obj = json.loads(command(bridge + ["capture", "--title", "附件", "--binary", "图.bin"], binary))
        digest = json.loads(command(native + ["show", obj["source"]]))["attachments"][0]["sha256"]
        file = json.loads(command(native + ["object", digest]))["path"]
        assert Path(file).read_bytes() == binary
        command(["git", "-C", data / "vault", "fsck", "--no-progress"])
        command(env + ["unlink", home + "/.zhifu"])
        print("PASS Windows + WSL installers, 16 concurrent captures, authorized history path, 4 runs and 2 replays, Unicode, binary transport, reindex and git fsck")


if __name__ == "__main__":
    main()
