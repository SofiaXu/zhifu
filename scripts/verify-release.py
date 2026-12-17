"""Smoke-test the actual release archives without using an installed profile."""
from pathlib import Path
from tempfile import TemporaryDirectory
import hashlib
import json
import os
import subprocess
import tarfile
import tomllib
from urllib.request import urlopen, Request
from urllib.parse import urlsplit, parse_qs
import zipfile

ROOT = Path(__file__).resolve().parents[1]
BUILD = "research-02"
VERSION = tomllib.loads((ROOT/"crates/cli/Cargo.toml").read_text(encoding="utf8"))["package"]["version"]
BASE = f"zhifu-{VERSION}-{BUILD}"
RELEASE = ROOT/"artifacts/release"/BUILD


def cli(args, **kwargs):
    return subprocess.check_output(args, timeout=120, **kwargs)


def windows(root):
    name = BASE+"-windows-x64"
    with zipfile.ZipFile(RELEASE/(name+".zip")) as archive:
        archive.extractall(root)
    install = root/name/"scripts/install.ps1"
    bin_dir, skills, home = root/"bin", root/"skills", root/"data"
    for _ in range(2):
        cli(["pwsh.exe", "-NoProfile", "-File", install, "-BinDir", bin_dir,
             "-SkillsDir", skills, "-DataDir", home])
    manifest = json.loads((root/name/"skills/manifest.json").read_text(encoding="utf8"))
    assert sorted(manifest) == sorted(p.parent.name for p in skills.glob("*/SKILL.md"))
    cmd = [bin_dir/"zhifu.exe","--home",home]
    assert json.loads(cli(cmd+["doctor"]))["build"]==BUILD
    app = subprocess.Popen(cmd+["serve"],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    try:
        link = urlsplit(json.loads(app.stdout.readline())["url"])
        base = "http://"+link.netloc
        token = parse_qs(link.fragment.split("?")[1])["token"][0]
        # Exercise repeated short-lived Windows connections, including both
        # static assets and requests that are dispatched to the worker pool.
        for _ in range(12):
            with urlopen(base,timeout=6) as response:
                assert b"zhifu-mode" in response.read()
        def post(op):
            request = Request(base+"/local/v1",json.dumps(op).encode(),{
                "Authorization":"Bearer "+token,"Origin":base,"Content-Type":"application/json"})
            with urlopen(request,timeout=10) as response:
                return json.load(response)
        for _ in range(12):
            assert post(dict(op="recall",query="",local_only=True))["items"]==[]
        post(dict(op="stop"))
        assert app.wait(timeout=10)==0
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=6)
    print("PASS archive Windows installer, second install, manifest, local API and shutdown")


def linux(root):
    name = BASE+"-linux-x64"
    path = RELEASE/(name+".tar.gz")
    with tarfile.open(path) as archive:
        assert all(m.isfile() and m.name.startswith(name+"/") and ".." not in Path(m.name).parts
                   for m in archive)
    script = """set -eu
export HOME=/tmp/test-home
mkdir -p "$HOME"
tar -xf /input.tar.gz -C /tmp
cd /tmp/"$1"
sh scripts/install.sh > /dev/null
test -f "$HOME/.local/bin/zhifu-web/index.html"
test -f "$HOME/.agents/skills/zhifu-reproduce/SKILL.md"
"$HOME/.local/bin/zhifu" doctor
"""
    info = cli(["docker","run","--rm","--network=none","--pull=never","--mount",
                f"type=bind,src={path},dst=/input.tar.gz,readonly","zhifu-research-build:local",
                "sh","-c",script,"sh",name])
    assert json.loads(info)["build"]==BUILD
    print("PASS isolated Linux tarball, installer, packaged UI, Skill and profile")


def check_contents(path):
    prefix = path.name.removesuffix(".zip").removesuffix(".tar.gz") + "/"
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            assert archive.testzip() is None
            assert archive.read(prefix + "LICENSE") == (ROOT/"LICENSE").read_bytes()
            names = archive.namelist()
    else:
        with tarfile.open(path) as archive:
            assert all(m.isfile() for m in archive)
            assert archive.extractfile(prefix + "LICENSE").read() == (ROOT/"LICENSE").read_bytes()
            names = archive.getnames()
    assert len(names) == len(set(names))
    assert all(n.startswith(prefix) and "\\" not in n and ".." not in n.split("/") for n in names)
    files = {n.removeprefix(prefix) for n in names}
    forbidden = {"artifacts", ".git", "node_modules", "target", "__pycache__", ".zhifu", ".codex"}
    assert not any(forbidden.intersection(n.split("/")) or Path(n).name.startswith(".env") for n in files)
    assert {"README.md", "skills/manifest.json"} <= files
    if prefix.endswith("-server-source/"):
        assert {"Cargo.lock", "web/pnpm-lock.yaml", "web/pnpm-workspace.yaml", "Dockerfile", "compose.yaml"} <= files
        assert "web/package-lock.json" not in files
        with tarfile.open(path) as archive:
            for name in files:
                assert archive.extractfile(prefix + name).read() == (ROOT/name).read_bytes(), name
    else:
        assert {"THIRD-PARTY-NOTICES.txt", "RUST-LIBRARY.html", "web/dist/index.html"} <= files
        assert "bin/zhifu" + (".exe" if path.suffix == ".zip" else "") in files


def main():
    assert (ROOT/"LICENSE").read_text(encoding="utf8").startswith("MIT License\n")
    for manifest in (ROOT/"crates").glob("*/Cargo.toml"):
        package = tomllib.loads(manifest.read_text(encoding="utf8"))["package"]
        assert (package["version"], package["license"]) == (VERSION, "MIT")
    web = json.loads((ROOT/"web/package.json").read_text(encoding="utf8"))
    assert (web["version"], web["license"]) == (VERSION, "MIT")
    assert web["packageManager"].startswith("pnpm@")
    checks=(RELEASE/"SHA256SUMS").read_text().splitlines()
    assert len(checks)==3
    assert {line.split()[1] for line in checks} == {
        BASE + suffix for suffix in ("-windows-x64.zip", "-linux-x64.tar.gz", "-server-source.tar.gz")
    }
    for line in checks:
        digest,name=line.split()
        assert Path(name).name==name and name.startswith(BASE)
        assert hashlib.sha256((RELEASE/name).read_bytes()).hexdigest()==digest
        check_contents(RELEASE/name)
    print("PASS checksums, project license, versions and contents for three archives")
    with TemporaryDirectory(dir=ROOT/"artifacts") as tmp:
        if os.name=="nt":
            windows(Path(tmp))
        linux(Path(tmp))


if __name__=="__main__":
    main()
