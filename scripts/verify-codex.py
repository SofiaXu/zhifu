"""Smoke-test the installed Codex CLI with a local Responses fixture. Never use a personal profile."""
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
import json
import os
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]
seen = []


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if not self.path.endswith("/responses"):
            self.send_error(404)
            return
        seen.append(json.dumps(json.loads(data), ensure_ascii=False))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        encoded = bytearray()
        item = dict(type="message", id="msg-1", role="assistant", status="completed",
                    content=[dict(type="output_text", text="ZHIFU_JOB_OK", annotations=[])])
        for i, event in enumerate([
            dict(type="response.created", response=dict(id="r-1", status="in_progress")),
            dict(type="response.output_item.added", output_index=0, item=dict(item, content=[], status="in_progress")),
            dict(type="response.output_text.delta", output_index=0, content_index=0, item_id=item["id"], delta="ZHIFU_JOB_OK"),
            dict(type="response.output_item.done", output_index=0, item=item),
            dict(type="response.completed", response=dict(id="r-1", status="completed", output=[item])),
        ]):
            event["sequence_number"] = i
            encoded.extend(("event: "+event["type"]+"\ndata: "+json.dumps(event)+"\n\n").encode())
        self.send_header("Content-Length", str(len(encoded)))
        self.end_headers()
        self.wfile.write(encoded)
        self.wfile.flush()


def main():
    binary = shutil.which("codex.cmd" if os.name == "nt" else "codex")
    if not binary:
        raise SystemExit("Codex CLI is required")
    with TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as http:
        root = Path(tmp)
        home = root / ".codex"
        home.mkdir()
        shutil.copytree(ROOT / "skills", root / ".agents" / "skills")
        config = f"""model_provider = "fixture"
model = "gpt-5.4"
[model_providers.fixture]
name = "Zhifu offline test"
base_url = "http://127.0.0.1:{http.server_port}/v1"
wire_api = "responses"
requires_openai_auth = false
"""
        (home / "config.toml").write_text(config, encoding="utf8")
        env = {k: v for k, v in os.environ.items() if k.upper() in {
            "PATH", "PATHEXT", "SYSTEMROOT", "COMSPEC", "WINDIR", "TEMP", "TMP", "LANG", "OS", "SYSTEMDRIVE", "PROGRAMFILES"
        }}
        env.update(CODEX_HOME=str(home), USERPROFILE=tmp, HOME=tmp, NO_PROXY="127.0.0.1,localhost",
                   XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=tmp, LOCALAPPDATA=tmp, APPDATA=tmp,
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1",
                   OPENAI_API_KEY="fixture-key", OPENAI_BASE_URL=f"http://127.0.0.1:{http.server_port}/v1")
        # Windows can also expose an existing Known Folder installation. Select
        # the fixture by path so duplicate names cannot mask the version tested.
        skill = (root / ".agents/skills/zhifu-organize/SKILL.md").resolve()
        mention = f"[$zhifu-organize]({skill.as_posix()})"
        Thread(target=http.serve_forever, daemon=True).start()
        result = subprocess.run([binary, "exec", "--ephemeral", "--skip-git-repo-check",
                                 "--sandbox", "read-only", f"{mention} ZHIFU_JOB discovery"],
                                env=env, cwd=root, timeout=60, capture_output=True)
        http.shutdown()
        if result.returncode or b"ZHIFU_JOB_OK" not in result.stdout:
            raise RuntimeError(result.stderr.decode(errors="replace")[-1400:])
        prompt = "\n".join(seen)
        expected = json.loads((ROOT / "skills/manifest.json").read_text(encoding="utf8"))
        missing = [name for name in expected if f"{name}/SKILL.md" not in prompt]
        loaded = (json.dumps(f"<path>{skill}</path>", ensure_ascii=False)[1:-1] in prompt
                  and "处理调度任务时" in prompt)
        if missing or not loaded:
            raise RuntimeError(f"Skill discovery failed: {missing}, explicit invocation: {loaded}")
        print(f"PASS Codex CLI discovered {len(expected)} Skills and loaded zhifu-organize in an isolated session (local model fixture)")


if __name__ == "__main__":
    main()
