"""Bundle release binaries and the self-hosted source tree from an explicit allowlist."""
from pathlib import Path
import hashlib
import io
import tarfile
import tomllib
import zipfile
import json
from notices import notices

root = Path(__file__).resolve().parents[1]
version = tomllib.loads((root / "crates/cli/Cargo.toml").read_text(encoding="utf8"))["package"]["version"]
build = "research-02"
release = root / "artifacts/release" / build
release.mkdir(parents=True, exist_ok=True)


def collect(*patterns):
    files = {}
    for glob in patterns:
        for path in root.glob(glob):
            if path.is_file() and not path.is_symlink():
                files[path.relative_to(root).as_posix()] = path
    return files


def bundle(label, files, windows=False):
    base = f"zhifu-{version}-{build}-{label}"
    path = release / (base + (".zip" if windows else ".tar.gz"))
    if windows:
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            for name, src in sorted(files.items()):
                archive.write(src, f"{base}/{name}")
        with zipfile.ZipFile(path) as archive:
            assert archive.testzip() is None
    else:
        with tarfile.open(path, "w:gz") as archive:
            for name, src in sorted(files.items()):
                info = tarfile.TarInfo(f"{base}/{name}")
                info.mode = 0o755 if name.startswith("bin/") or name.endswith((".sh", "zhifu-wsl")) else 0o644
                body = src.read_bytes()
                info.size = len(body)
                archive.addfile(info, io.BytesIO(body))
        with tarfile.open(path) as archive:
            for name, src in files.items():
                assert archive.extractfile(f"{base}/{name}").read() == src.read_bytes()
    print(path.name, path.stat().st_size)
    return hashlib.sha256(path.read_bytes()).hexdigest() + "  " + path.name + "\n"


common = collect("LICENSE", "README.md", "AGENTS.md", "docs/**/*.md", "skills/*/SKILL.md", "skills/manifest.json")
assert "LICENSE" in common
assert sorted(json.loads((root / "skills/manifest.json").read_text(encoding="utf8"))) == sorted(p.parent.name for p in root.glob("skills/*/SKILL.md"))
local = common | collect("scripts/install.*", "scripts/schedule.*", "scripts/zhifu-wsl", "web/dist/**/*")
local.update(notices(root))
assert "web/dist/index.html" in local
server = common | collect("Cargo.*", ".gitattributes", ".gitignore", "Dockerfile", ".dockerignore",
                          "compose.yaml", "crates/**/Cargo.toml", "crates/**/*.rs", "crates/**/*.sql",
                          "scripts/*.sh", "scripts/*.py", "scripts/*.ps1", "scripts/zhifu-wsl",
                          "web/package.json", "web/pnpm-lock.yaml", "web/pnpm-workspace.yaml",
                          "web/*.ts", "web/tsconfig.json", "web/index.html",
                          "web/public/**/*", "web/src/**/*", "web/tests/**/*")
win = root / "target/release/zhifu.exe"
linux = root / "artifacts/zhifu-linux"
assert win.read_bytes()[:2] == b"MZ" and linux.read_bytes()[:4] == b"\x7fELF"
for binary in (win, linux):
    data = binary.read_bytes().lower()
    for directory in (root, Path.home()):
        for path in {str(directory), directory.as_posix()}:
            if any(path.encode(fmt).lower() in data for fmt in ("utf8", "utf-16le")):
                raise ValueError(f"Local path embedded in {binary.name}. Rebuild with --remap-path-prefix.")
checks = bundle("windows-x64", local | {"bin/zhifu.exe": win}, True)
checks += bundle("linux-x64", local | {"bin/zhifu": linux})
checks += bundle("server-source", server)
(release / "SHA256SUMS").write_bytes(checks.encode())
