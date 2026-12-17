"""Check local links, Markdown heading fragments and skill entry points."""
from pathlib import Path
from urllib.parse import unquote
import re
import sys
import json

root = Path(__file__).resolve().parents[1]
docs = [*root.glob("*.md"), *root.glob("docs/**/*.md"), *root.glob("skills/**/*.md")]
errors = []
for path in docs:
    source = path.read_text(encoding="utf-8")
    if "{{" in source or ".template" in source:
        errors.append((path, "template residue"))
    if path.name == "SKILL.md":
        if not re.match(r"^---\nname: "+re.escape(path.parent.name)+r"\ndescription: .+\n---\n", source):
            errors.append((path, "invalid skill front matter"))
    source = re.sub(r"(?s)" + chr(96) + r".*?" + chr(96), "", source)
    for href in re.findall(r"\]\(([^)]+)\)", source):
        if href.startswith(("https://", "http://")):
            continue
        loc, _, fragment = unquote(href).partition("#")
        dest = (path.parent / loc).resolve() if loc else path
        if not dest.is_relative_to(root) or not dest.is_file():
            errors.append((path, href))
        elif fragment:
            headings = re.findall(r"^#+ (.+)$", dest.read_text(encoding="utf-8"), re.M)
            if fragment not in [h.strip().lower().replace(" ", "-") for h in headings]:
                errors.append((path, href))
expected = json.loads((root/"skills/manifest.json").read_text(encoding="utf8"))
if sorted(expected) != sorted(p.parent.name for p in root.glob("skills/*/SKILL.md")):
    errors.append((root, "skills differ from manifest"))
for path, error in errors:
    print(path.relative_to(root), error)
print(len(docs), "documents checked,", len(errors), "issue(s)")
sys.exit(bool(errors))
