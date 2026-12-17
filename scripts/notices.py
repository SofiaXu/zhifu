"""Collect upstream notices for the two desktop clients from locked dependencies."""
import json
from pathlib import Path
import shutil
import subprocess


def notices(root: Path):
    def run(*args):
        return subprocess.check_output(args, cwd=root).decode("utf-8").strip()

    def read(path):
        return path.read_text(encoding="utf-8-sig").strip()

    # Keep full text for each component, including supplemental notices.
    def texts(directory):
        prefixes = ("license", "licence", "notice", "copyright", "copying")
        return [read(p) for p in sorted(directory.iterdir())
                if p.is_file() and not p.is_symlink() and p.name.lower().startswith(prefixes)]

    web = root / "web"
    pnpm = shutil.which("pnpm")
    if not pnpm:
        raise FileNotFoundError("Install the pnpm version pinned in web/package.json")
    pending = json.loads(run(pnpm, "--dir", "web", "list", "--prod", "--depth", "Infinity", "--json"))
    modules = {}
    while pending:
        item = pending.pop()
        for group in ("dependencies", "optionalDependencies"):
            pending.extend(item.get(group, {}).values())
        if "from" in item:
            modules[item["from"], item["version"]] = Path(item["path"])
    declared = json.loads(read(web / "package.json"))["dependencies"]
    if not set(declared.items()).issubset(modules):
        raise ValueError("Restore the web dependencies with pnpm install --frozen-lockfile")
    parts = ["Zhifu desktop clients / Third-party notices",
             "These notices apply to the named dependencies. Source links identify the "
             "unmodified upstream packages. See also RUST-LIBRARY.html."]
    # A few published archives declare the license but omit its text.
    mit = read(web / "node_modules/react/LICENSE")
    mit = mit[mit.index("Permission is hereby granted"):]
    for (name, version), path in sorted(modules.items()):
        package = json.loads(read(path / "package.json"))
        if (package["name"], package["version"]) != (name, version):
            raise ValueError(f"Unexpected pnpm package for {name}@{version}")
        body = texts(path)
        if not body and name in ("rehype-katex", "remark-math") and package["license"] == "MIT":
            body = ["Copyright (c) Junyoung Choi\n\n" + mit]
        if not body:
            raise ValueError(f"Missing pnpm notice for {name}")
        parts.extend([f"Web: {name}@{version} ({package['license']})\n"
                      f"https://www.npmjs.com/package/{name}/v/{version}", *body])

    packages = {}
    for platform in ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"):
        metadata = json.loads(run("cargo", "metadata", "--locked", "--format-version=1",
                                  "--filter-platform", platform))
        tree = run("cargo", "tree", "--locked", "--target", platform, "--prefix", "none",
                   "--edges", "normal,build", "-p", "zhifu", "--format", "{p}")
        selected = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
        for dep in metadata["packages"]:
            key = dep["name"], "v" + dep["version"]
            if dep["source"] and key in selected:
                packages[key] = dep
    mpl = next(read(Path(p["manifest_path"]).parent / "LICENSE")
               for p in packages.values() if p["name"] == "cssparser" and p["license"] == "MPL-2.0")
    for (name, _), package in sorted(packages.items()):
        version, license_id = package["version"], package["license"]
        body = texts(Path(package["manifest_path"]).parent)
        if not body and name == "selectors" and license_id == "MPL-2.0":
            body = [mpl]
        if not body and name in ("mac", "adobe-cmap-parser", "pdf-extract", "type1-encoding-parser"):
            if "MIT" in license_id:
                author = package["authors"][0].split(" <")[0]
                body = [f"Copyright (c) {author}\n\n" + mit]
        if not body:
            raise ValueError(f"Missing crate notice for {name} {version}")
        parts.extend([f"Rust: {name} {version} ({license_id})\n"
                      f"https://crates.io/api/v1/crates/{name}/{version}/download", *body])
    out = root / "artifacts/THIRD-PARTY-NOTICES.txt"
    out.write_text("\n\n".join(parts) + "\n", encoding="utf-8", newline="\n")
    rust = Path(run("rustc", "--print", "sysroot")) / "share/doc/rust/COPYRIGHT-library.html"
    if not rust.is_file():
        raise FileNotFoundError("Install the rust-docs component for the Rust library notices")
    return {out.name: out, "RUST-LIBRARY.html": rust}
