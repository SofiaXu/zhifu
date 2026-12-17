"""End-to-end research case. Local Docker, two real profiles, real CLI/API, deterministic model."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.request import urlopen
import json
import os
import secrets
import socket
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target" / "debug"
EXT = ".exe" if os.name == "nt" else ""
PROMPTS = []


class Model(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    wbufsize = 64 * 1024

    def handle_one_request(self):
        try:
            return super().handle_one_request()
        except ConnectionResetError:
            # Windows closes idle keep-alive sockets when the test server exits.
            self.close_connection = True

    def log_message(self, *args):
        pass

    def do_POST(self):
        assert self.path == "/responses"
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        PROMPTS.append(data["input"])
        info = json.loads(data["input"])
        if "submission" in info:
            doc = info["submission"]
            out = dict(title=doc["title"], body=doc["body"], quote=doc["body"][:12],
                       tags=["基准"], status="已否定")
        else:
            out = dict(answer="计时器错误，原提速结论已撤销。", citation_ids=[info["evidence"][0]["id"]])
        response = dict(status="completed", usage=dict(total_tokens=123),
                        output=[dict(type="message", content=[dict(type="output_text", text=json.dumps(out))])])
        encoded = json.dumps(response).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(encoded)))
        self.end_headers()
        self.wfile.write(encoded)
        self.wfile.flush()


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True).strip()


@contextmanager
def server():
    password = secrets.token_hex(16)
    db = docker("run", "--rm", "-d", "-e", "POSTGRES_PASSWORD="+password,
                "-p", "127.0.0.1::5432", "postgres:17-alpine")
    try:
        db_bind = docker("port", db, "5432/tcp")
        assert db_bind.startswith("127.0.0.1:")
        for attempt in range(60):
            if "accepting" in subprocess.run(["docker", "exec", db, "pg_isready", "-h", "127.0.0.1", "-U", "postgres"],
                                             capture_output=True, text=True).stdout:
                break
            time.sleep(0.5)
        with ThreadingHTTPServer(("127.0.0.1", 0), Model) as mock:
            Thread(target=mock.serve_forever, daemon=True).start()
            with socket.socket() as s:
                s.bind(("127.0.0.1", 0))
                bind = f"127.0.0.1:{s.getsockname()[1]}"
            env = dict(os.environ, DATABASE_URL=f"postgres://postgres:{password}@{db_bind}/postgres",
                       ZHIFU_ADMIN_PASSWORD=password, ZHIFU_LISTEN=bind,
                       DEEPSEEK_BASE_URL=f"http://127.0.0.1:{mock.server_port}", DEEPSEEK_API_KEY="fixture")
            app = subprocess.Popen([BIN/("zhifu-server"+EXT)], cwd=ROOT, env=env)
            try:
                url = "http://"+bind
                for _ in range(60):
                    if app.poll() is not None:
                        raise RuntimeError("server exited")
                    try:
                        with urlopen(url+"/health", timeout=1) as r:
                            assert json.load(r)["ok"]
                        break
                    except OSError:
                        time.sleep(0.3)
                else:
                    raise RuntimeError("server did not start")
                yield url, password
            finally:
                app.terminate()
                app.wait(timeout=10)
                mock.shutdown()
    finally:
        docker("stop", "-t", "3", db)


def cli(home, *args, data=""):
    out = subprocess.check_output([BIN/("zhifu"+EXT), "--home", home, *args],
                                  input=data.encode(), cwd=ROOT, timeout=30)
    return json.loads(out)


def main():
    with server() as (url, password), TemporaryDirectory() as tmp:
        env = dict(os.environ, ZHIFU_TEST_SYNC_URL=url, ZHIFU_TEST_SYNC_ADMIN_PASSWORD=password)
        subprocess.run(["cargo", "test", "--locked", "-p", "zhifu", "sync::tests::private_two_devices", "--", "--ignored"],
                       cwd=ROOT, env=env, check=True)
        a, b = Path(tmp)/"A", Path(tmp)/"B"
        for profile in a, b:
            cli(profile, "init")
            cli(profile, "sync", "login", "--server", url, "--username", "admin", "--password-stdin", data=password+"\n")
        src = []
        for i, mat in enumerate(["论文第 2 页，分块算法", "失败", "失败", "基准提升 12%", "计时器错误"]):
            src.append(cli(a, "capture", "--title", f"记录 {i}", "--project", "cache", "--event", str(i),
                           data="PRIVATE_RAW "+mat)["inbox"])
        proposal = dict(title="矩阵优化", body="两次失败，第三次提速 12%。", tags=["研究共享"],
                        status="实验支持", sources=src[:4])
        first = cli(a, "organize", data=json.dumps(proposal))["note"]
        cli(a, "sync", "run")
        cli(b, "sync", "run")
        assert cli(b, "show", first["id"])["status"] == "实验支持"
        proposal.update(id=first["id"], base=first["updated"], sources=[src[4]],
                        body="计时器错误，撤销提速结论。", status="已否定")
        cli(a, "organize", data=json.dumps(proposal))
        cli(a, "sync", "run")
        cli(b, "sync", "run")
        note = cli(b, "show", first["id"])
        assert note["status"] == "已否定" and len(note["links"]) == 5
        assert not PROMPTS and not cli(a, "team", "publish", "--dry-run")
        cli(a, "team", "rule", "--tag", "研究共享")
        job = cli(a, "team", "publish")[0]
        assert cli(a, "team", "publish")[0]["id"] == job["id"]
        for _ in range(30):
            status = cli(b, "team", "status")[0]
            if status["status"] == "published":
                break
            time.sleep(0.5)
        else:
            raise RuntimeError("no publication")
        answer = cli(b, "team", "ask", "矩阵优化")
        assert answer["citations"][0]["id"] == status["entry_id"] and not answer["fallback"], (answer, status, len(PROMPTS))
        assert all("PRIVATE_RAW" not in p and first["id"] not in p for p in PROMPTS), "private data reached the model"
        assert len(PROMPTS) == 2, (len(PROMPTS), [list(json.loads(p)) for p in PROMPTS], status)
        cli(a, "team", "withdraw", job["id"])
        assert not cli(b, "team", "search", "矩阵优化")
        print("PASS two devices, correction, authorized auto-share, idempotent publication, cited answer, withdrawal, private isolation")


if __name__ == "__main__":
    main()
