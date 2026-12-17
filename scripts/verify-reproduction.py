"""Verify safe local execution on isolated synthetic inputs. No images are pulled."""
import argparse
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug" / ("zhifu.exe" if os.name == "nt" else "zhifu")


def run(root, lean_image):
    v = root / "profile"
    src = root / "input"
    src.mkdir()
    recipe = src / "recipe.json"

    def cli(*args, ok=True):
        result = subprocess.run([BIN, "--home", v, *args], capture_output=True, timeout=45)
        assert (result.returncode == 0) == ok, (args, result.stderr)
        if ok:
            return json.loads(result.stdout)

    def case(expected, **options):
        data = dict(project="fixture", image="debian:bookworm-slim")
        data.update(options)
        recipe.write_text(json.dumps(data), encoding="utf8")
        cli("reproduce", "approve", "demo", "--file", recipe)
        info = cli("reproduce", "run", "demo")
        out = (v / "local/verification/runs" / info["run"] / "output.log").read_text(encoding="utf8")
        assert info["status"] == expected, (info, out[:500])
        print("PASS", expected, options.get("lean", {}).get("theorem", options.get("command", [""])[0]))

    cli("init")
    (src / "data.txt").write_text("42", encoding="utf8")
    case("passed", command=["sh", "-c", "test $(id -u) = 65534 && test ! -w /input && test ! -w /etc && test ! -e /var/run/docker.sock && test ! -e /sys/class/net/eth0 && cat data.txt"],
         inputs=["data.txt"], expect="42")
    (src / "data.txt").write_text("43", encoding="utf8")
    cli("reproduce", "run", "demo", ok=False)
    recipe.write_text("{}", encoding="utf8")
    cli("reproduce", "run", "demo", ok=False)
    case("failed", command=["false"])
    case("failed", command=["echo", "result"], expect="different")
    case("timeout", command=["sleep", "30"], seconds=1)
    if lean_image:
        for name, proof, verdict in [("valid", "rfl", "passed"), ("gap", "by sorry", "unknown"),
                                     ("incorrect", "by exact False.elim", "failed")]:
            (src / "Check.lean").write_text(f"theorem {name} : 1+1=2 := {proof}\n", encoding="utf8")
            case(verdict, image=lean_image, inputs=["Check.lean"], lean={"file":"Check.lean", "theorem":name})
    cli("reproduce", "revoke", "demo")
    cli("reproduce", "run", "demo", ok=False)
    report = cli("reproduce", "list")
    assert not report["recipes"] and len(report["runs"]) == (7 if lean_image else 4)
    print("PASS changed inputs and recipe blocked, revocation, preserved observations")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--lean-image", help="local image containing lean on PATH")
    with TemporaryDirectory() as tmp:
        run(Path(tmp), parser.parse_args().lean_image)
