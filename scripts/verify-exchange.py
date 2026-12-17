"""Real PostgreSQL, CLI and HTTP on loopback. No user's home, server or model."""
import http.client
import importlib.util
import json
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import parse_qs, urlsplit
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("flow", Path(__file__).with_name("verify-flow.py"))
flow = importlib.util.module_from_spec(spec)
spec.loader.exec_module(flow)
cli = flow.cli
project = "experiment-fixture"


class Link(BaseHTTPRequestHandler):
    """A local fault-injection proxy, forwarding only to this test server."""
    protocol_version = "HTTP/1.1"
    wbufsize = 65536
    origin = None
    fail_second_page = False
    forbid_index = False
    index_requests = []

    def log_message(self, *args):
        pass

    def handle_one_request(self):
        try:
            return super().handle_one_request()
        except ConnectionResetError:
            self.close_connection = True

    def do_GET(self):
        location = urlsplit(self.path)
        query = parse_qs(location.query)
        if location.path.endswith("/team/index"):
            self.index_requests.append(query)
            if self.forbid_index:
                self.send_error(403)
                return
        if self.command == "GET" and location.path.endswith("/private/records"):
            assert "scope" in query and "project" not in query
            if self.fail_second_page and query["after"] == ["1"]:
                self.send_error(409)
                return
        headers = {k: v for k, v in self.headers.items()
                   if k.lower() in {"authorization", "content-type"}}
        upstream = http.client.HTTPConnection(self.origin, timeout=15)
        try:
            body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
            upstream.request(self.command, self.path, body=body, headers=headers)
            reply = upstream.getresponse()
            content = reply.read()
            self.send_response(reply.status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(content)))
            self.end_headers()
            self.wfile.write(content)
            self.wfile.flush()
        finally:
            upstream.close()

    do_POST = do_GET


class Bridge(ThreadingHTTPServer):
    def __exit__(self, *args):
        self.shutdown()
        self.server_close()


def reject(home, *args, contains=None, data=""):
    p = subprocess.run([flow.BIN/("zhifu"+flow.EXT), "--home", home, *args],
                       input=data.encode(), capture_output=True, timeout=30)
    assert p.returncode and "error" in json.loads(p.stderr), (args, p.returncode)
    if contains:
        assert contains in json.loads(p.stderr)["error"], args
    assert not p.stdout, "a rejected operation exposed data"


def run(work):
    a, b, c = (work / label for label in ("A", "B", "C"))
    for home in (a, b, c):
        cli(home, "init")
    assert cli(a, "exchange", "index") == []
    container = []
    original = flow.docker

    def docker(*args):
        output = original(*args)
        if args[0] == "run":
            container.append(output)
        return output

    flow.docker = docker
    with flow.server() as (url, password), Bridge(("127.0.0.1", 0), Link) as proxy:
        Link.origin = urlsplit(url).netloc
        bridge = "http://127.0.0.1:" + str(proxy.server_port)
        Thread(target=proxy.serve_forever, daemon=True).start()

        def api(path, token="", data=None, method=None, status=200):
            payload = json.dumps(data).encode() if data else None
            upstream = http.client.HTTPConnection(Link.origin, timeout=20)
            headers = {"Content-Type": "application/json"}
            if token:
                headers["Authorization"] = "Bearer "+token
            try:
                upstream.request(method or ("POST" if data is not None else "GET"),
                                 "/api/v1/" + path, body=payload, headers=headers)
                response = upstream.getresponse()
                assert response.status == status, (path, response.status, status)
                return json.load(response)
            finally:
                upstream.close()

        def login(home, name, endpoint=url):
            cli(home, "sync", "login", "--server", endpoint, "--username", name,
                "--password-stdin", data=password+"\n")

        admin = api("auth/login", data=dict(username="admin", password=password))["token"]
        inv = api("admin/invites", admin, {})["invite"]
        reg = api("auth/register", data=dict(username="member", password=password, invite=inv))
        user, uid = reg["token"], reg["user"]["id"]
        login(a, "member")
        login(b, "member", bridge)
        login(c, "admin")
        ids = []
        for n in range(3):
            fixture = dict(kind="experiment", project=project, title="优化",
                           summary="aggregate-only-sentinel", run=f"trial-{n}", status="失败")
            ids.append(cli(a, "research", "add", data=json.dumps(fixture))["id"])
        assert len(set(ids)) == 3
        correction = dict(kind="claim", project=project, title="更正", summary="口径不一致",
                          links=[{"rel":"更正", "target":ids[0]}])
        ids.append(cli(a, "research", "add", data=json.dumps(correction))["id"])
        cli(a, "research", "add", data=json.dumps(dict(fixture, project="separate")))
        reject(a, "exchange", "run", "--project", project)
        cli(a, "sync", "run")
        assert api("private/records?project="+project, user)["head"] == 0
        for home in (a, b):
            cli(home, "exchange", "allow", "--project", project)
        assert cli(a, "exchange", "run", "--project", project)["pushed"] == 4
        assert api("private/records?project="+project, admin)["items"] == []
        assert not api("private/records?project=separate", user)["items"]
        rows = api("private/records?project="+project, user)["items"]
        assert {r["id"] for r in rows} == set(ids)
        for extra in ({"locator":"/home/a/session"}, {"summary":"[private]"},
                      {"summary":"password=never-upload"}, {"raw":"transcript"},
                      {"summary":"user@example.org"}):
            api("private/records", user, dict(project=project, record=dict(rows[0]["record"], **extra)),
                status=422 if "raw" in extra else 400)
        Link.fail_second_page = True
        reject(b, "exchange", "run", "--project", project, "--limit", "1", contains="冲突")
        assert cli(b, "exchange", "status")["projects"][0]["cursor"] == 1
        Link.fail_second_page = False
        assert cli(b, "exchange", "run", "--project", project, "--limit", "1")["pulled"] == 3
        assert cli(b, "exchange", "run", "--project", project)["pushed"] == 0
        assert {r["id"] for r in cli(b, "research", "overview")["records"]} == set(ids)
        api("admin/users/"+uid, admin, dict(quota_bytes=0), method="PATCH")
        cli(b, "research", "add", data=json.dumps(dict(fixture, run="extra")))
        reject(b, "exchange", "run", "--project", project, contains="配额不足")
        api("admin/users/"+uid, admin, dict(quota_bytes=1000000), method="PATCH")
        assert cli(b, "exchange", "run", "--project", project)["pushed"] == 1
        assert cli(a, "exchange", "run", "--project", project)["pulled"] == 1
        cli(a, "exchange", "revoke", "--project", project)
        reject(a, "exchange", "run", "--project", project)
        assert not flow.PROMPTS
        print("PASS summary consent, isolation, quota, independent runs, correction, checkpoint/replay", flush=True)

        ticket = api("team/submissions", user, dict(title="团队测试", source="试验 1", body="已公开片段"))
        for _ in range(45):
            entries = cli(b, "exchange", "index")
            if entries:
                break
            time.sleep(0.2)
        assert len(entries) == 1 and entries[0]["body"] == "已公开片段"
        assert not (b / "cache/team/team-index.dat").exists()
        assert cli(b, "exchange", "cache", "--hours", "48")["cache"]["effective_hours"] == 24
        assert cli(b, "exchange", "index") == entries
        assert Link.index_requests[-1]["after"] == ["1"]
        assert not set(Link.index_requests[-1]) - {"after", "epoch", "until", "limit"}
        api("admin/settings", admin, dict(offline_hours=0), method="PATCH")
        assert cli(b, "exchange", "index") == entries
        assert cli(b, "exchange", "status")["cache"]["entries"] == 0
        cli(c, "admin", "configure", data=json.dumps(dict(offline_hours=3)))
        assert cli(b, "exchange", "cache", "--hours", "10")["cache"]["effective_hours"] == 3
        Link.forbid_index = True
        reject(b, "exchange", "index")
        assert cli(b, "exchange", "status")["cache"]["entries"] == 0
        Link.forbid_index = False
        cli(b, "exchange", "cache", "--hours", "10")
        assert cli(b, "exchange", "index") == entries
        api("team/submissions/"+ticket["id"]+"/withdraw", user, {})
        assert cli(b, "exchange", "index") == []
        assert Link.index_requests[-1]["after"] == ["1"]
        assert cli(b, "exchange", "status")["cache"]["entries"] == 0
        assert api("team/index?after=1", user)["items"][0]["entry"] is None
        assert all("aggregate-only-sentinel" not in p for p in flow.PROMPTS)
        audit = json.dumps(api("admin/audit", admin))
        assert all(text not in audit for text in ("aggregate-only-sentinel", project, ids[0]))
        print("PASS published-only index, incremental tombstone, admin limit, 403, sanitized audit", flush=True)

        api("team/submissions", user, dict(title="再次投稿", source="试验 2", body="短时缓存"))
        for _ in range(45):
            if cli(b, "exchange", "index"):
                break
            time.sleep(0.2)
        assert cli(b, "exchange", "status")["cache"]["entries"] == 1
        api("admin/users/"+uid+"/revoke", admin, {})
        reject(b, "exchange", "index")
        assert cli(b, "exchange", "status")["cache"]["entries"] == 0
        login(b, "admin", bridge)
        reject(b, "exchange", "allow", "--project", project)
        assert cli(b, "exchange", "status")["projects"] == []
        assert cli(b, "exchange", "cache", "--hours", "2")["cache"]["entries"] == 1
        cli(b, "sync", "logout")
        assert cli(b, "exchange", "index") == []
        assert not (b / "cache/team/team-index.dat").exists()
        login(b, "member", bridge)
        assert len(container) == 1
        docker("exec", container[0], "psql", "-U", "postgres", "-v", "ON_ERROR_STOP=1", "-c",
               f"UPDATE sessions SET expires_at=now()+interval '6 seconds' WHERE user_id='{uid}'")
        ttl = cli(b, "exchange", "cache", "--hours", "2")["cache"]["expires_at"]
        assert ttl <= time.time()+7
        proxy.shutdown()
        proxy.server_close()
        assert cli(b, "exchange", "index")[0]["body"] == "短时缓存"
        time.sleep(max(0, ttl-time.time()+0.3))
        assert cli(b, "exchange", "status")["cache"]["entries"] == 0
        reject(b, "exchange", "index")
        print("PASS 401/revocation, account switching, logout, offline read and session-bound expiry", flush=True)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("This verification script requires assertions enabled")
    workspace = flow.ROOT / "artifacts"
    workspace.mkdir(exist_ok=True)
    with TemporaryDirectory(prefix="exchange-", dir=workspace) as tmp:
        work = Path(tmp)
        for binary in ("zhifu", "zhifu-server"):
            shutil.copy2(flow.BIN/(binary+flow.EXT), work)
        flow.BIN = work
        run(work)
