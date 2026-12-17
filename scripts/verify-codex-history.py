"""Exercise the real Codex App Server exclusively against a temporary home.

The only model endpoint is verify-codex.py's local Responses fixture. No
history files, environment credentials or real profile are read by the test.
"""
from http.server import ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
import importlib.util
import json
import os
import shutil
import subprocess
import sys

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("fixture", Path(__file__).with_name("verify-codex.py"))
fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)


class HistoryFixture(fixture.Fixture):
    def do_POST(self):
        # Scheduled-work markers are intentionally discarded by the importer.
        # Replace that marker with an equal-width answer, preserving SSE lengths.
        output = self.wfile

        class Rewrite:
            def write(self, block):
                return output.write(block.replace(b"ZHIFU_JOB_OK", b"LAB_REPLY_OK"))

            def flush(self):
                output.flush()

        self.wfile = Rewrite()
        try:
            super().do_POST()
        finally:
            self.wfile = output


def main():
    binary = shutil.which("codex.cmd" if os.name == "nt" else "codex")
    zhifu = fixture.ROOT / "target" / "debug" / ("zhifu.exe" if os.name == "nt" else "zhifu")
    if not binary or not zhifu.is_file():
        raise SystemExit("Requires Codex CLI and cargo build --locked -p zhifu")
    with TemporaryDirectory(prefix="zhifu-codex-") as tmp, ThreadingHTTPServer(("127.0.0.1", 0), HistoryFixture) as http:
        root = Path(tmp).resolve()
        home, project, other, scratch, vault = (root / d for d in (".codex", "lab", "other", "scratch", "vault"))
        for folder in (home, project, other, scratch):
            folder.mkdir()
        endpoint = f"http://127.0.0.1:{http.server_port}/v1"
        (home / "config.toml").write_text(f"""model_provider = "fixture"
model = "gpt-5.4"
check_for_update_on_startup = false
cli_auth_credentials_store = "file"
[model_providers.fixture]
name = "Zhifu offline history test"
base_url = "{endpoint}"
wire_api = "responses"
requires_openai_auth = false
""", encoding="utf-8")
        env = {k: v for k, v in os.environ.items() if k.upper() in {
            "PATH", "PATHEXT", "SYSTEMROOT", "COMSPEC", "WINDIR", "LANG", "OS", "SYSTEMDRIVE", "PROGRAMFILES"
        }}
        env.update(CODEX_HOME=str(home), HOME=tmp, USERPROFILE=tmp, XDG_CONFIG_HOME=tmp,
                   XDG_DATA_HOME=tmp, LOCALAPPDATA=tmp, APPDATA=tmp, TMPDIR=str(scratch),
                   TMP=str(scratch), TEMP=str(scratch), OPENAI_API_KEY="fixture-key",
                   OPENAI_BASE_URL=endpoint, NO_PROXY="127.0.0.1,localhost",
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1")

        def run(command, cwd):
            out = subprocess.run(command, env=env, cwd=cwd, timeout=60, capture_output=True)
            if out.returncode:
                raise RuntimeError(out.stderr.decode(errors="replace")[-1000:].replace(tmp, "<temporary>"))
            return out.stdout

        def imports(*args):
            return json.loads(run([str(zhifu), "--home", str(vault), "imports", *args], root))

        Thread(target=http.serve_forever, daemon=True).start()
        try:
            for cwd, marker in [(project, "SYNTHETIC_ALLOWED"), (other, "SYNTHETIC_OUTSIDE")]:
                result = run([binary, "exec", "--skip-git-repo-check", "--sandbox", "read-only",
                              f"{marker} simulated benchmark failed after eight iterations."], cwd)
                if b"LAB_REPLY_OK" not in result:
                    raise RuntimeError("Local Responses fixture did not answer")
            count = len(fixture.seen)
            run([str(zhifu), "--home", str(vault), "init"], root)
            imports("allow", "--project", "lab", "--path", str(project), "--codex")
            progress = imports("discover", "--project", "lab")
            assert progress["pending"] == 1, progress
            assert progress["projects"][0]["scan_failures"] == 0, progress
            preview = imports("preview", "--project", "lab")
            assert preview["items"][0]["kind"] == "codex" and "SYNTHETIC_ALLOWED" not in str(preview)
            imports("authorize", "--project", "lab", "--host", "local-fixture")
            batch = imports("batch", "--project", "lab", "--host", "local-fixture")
            assert len(batch["items"]) == 1
            text = batch["items"][0]["text"]
            assert "SYNTHETIC_ALLOWED" in text and "LAB_REPLY_OK" in text
            assert "SYNTHETIC_OUTSIDE" not in text and len(fixture.seen) == count
            print("PASS isolated Codex App Server history, exact cwd, synthetic persisted turn, no model call during discovery")
        finally:
            http.shutdown()


if __name__ == "__main__":
    main()
