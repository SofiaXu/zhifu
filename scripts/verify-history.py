"""Two synthetic source trees, independent profiles, real PostgreSQL and CLI.

The host returns fixed paraphrases so runs require no model credentials.
Use an isolated loopback proxy to interrupt one page, then resume normally.
"""
import http.client
import importlib.util
import json
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import urlsplit

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("exchange", Path(__file__).with_name("verify-exchange.py"))
exchange = importlib.util.module_from_spec(spec)
spec.loader.exec_module(exchange)
flow, reject = exchange.flow, exchange.reject
cli = flow.cli
project = "synthetic-kernel"
other = "synthetic-renderer"
host = "synthetic"
timestamp = "2026-06-15T02:10:00Z"

# The unrephrased source, sensitive lines and excluded files have distinct markers.
# Only the first category may appear in a batch, none may appear in an upload.
sensitive = ("RAW_SECRET", "RAW_PATH", "RAW_EXCLUDED", "RAW_PRIVATE", "[private]")
raw_run = "RAW_FAILED 4096 阶矩阵分块，块大小 128，每轮都因内存不足失败。"
answers = {
    "RAW_SHARED": ("矩阵分块测试需求", "先对齐新旧实现的基准与计时区间。", "已记录"),
    "RAW_OPT": ("优化方案", "先采用宽度为 64 的子块以缩小工作集。", "已记录"),
    "RAW_TIMER": ("基准计时器缺陷", "优化版跳过了预热耗时，等口径重测的差距不足 1%。", "已记录"),
    "RAW_FAILED": ("矩阵分块内存不足", "块宽 128 时容量限制导致试验中止。", "失败"),
    "RAW_FASTER": ("矩阵分块计时", "块宽 64 的原始报告给出 12% 的性能增益。", "待验证"),
}


def fixture(root, side):
    root.mkdir()
    common = dict(id="common", role="user", timestamp=timestamp,
                  text="RAW_SHARED 需要核实矩阵分块的新旧测试口径，参考 /tmp/RAW_PATH/log\n"
                       "password=RAW_SECRET")
    unique = dict(id=f"local-{side}", role="assistant", timestamp=timestamp,
                  text=("RAW_OPT 建议试试 64 的分块来优化缓存命中率。" if side == "A" else
                        "RAW_TIMER 发现基准错误，新版未计预热，统一计时后复测差异在 1% 以内。"))
    private = dict(id="private", role="user", timestamp=timestamp,
                   text="[private] RAW_PRIVATE 这部分仅限本机。")
    first = dict(run_id="trial-1", text=raw_run, timestamp=timestamp)
    second = (dict(run_id="trial-fast", text="RAW_FASTER 块宽 64 的第一次基准比原版快了 12%。",
                   timestamp=timestamp) if side == "A" else dict(first, run_id="trial-2"))
    for name, rows in {
        "conversations": [common, unique, private],
        "runs": [first, second],
        "unrelated": [dict(common, id="exclude", text="RAW_EXCLUDED 不在所选目录范围内的材料")],
    }.items():
        (root / (name + ".jsonl")).write_text(
            "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in rows), encoding="utf-8")


def summarize(item):
    text = item["text"]
    assert not any(marker in text for marker in sensitive)
    marker = text.split()[0]
    title, summary, status = answers[marker]
    experiment = marker in {"RAW_FAILED", "RAW_FASTER"}
    assert item["kind"] == ("log" if experiment else "conversation")
    answer = dict(id=item["id"], kind="experiment" if experiment else "evidence",
                  title=title, summary=summary, status=status)
    if experiment:
        answer.update(conditions="4096 阶矩阵", params={"block": "128" if marker == "RAW_FAILED" else "64"})
    return answer


def overview(home):
    return cli(home, "research", "overview", "--project", project)


def ids(view):
    return {r["id"] for r in view["records"]}


def import_sources(home, source):
    def call(command, *args):
        return cli(home, "imports", command, "--project", project, *args)

    call("allow", "--path", source, "--host", host, "--exclude", "unrelated.jsonl")
    call("budget", "--items", "10", "--tokens", "2048")
    state = call("discover", "--budget", "1")
    assert state["pending"] == 1 and not state["projects"][0]["scan_complete"]
    assert call("pause")["projects"][0]["state"] == "paused"
    reject(home, "imports", "batch", "--project", project, "--host", host)
    assert call("resume")["pending"] == 1
    for _ in range(8):
        state = call("discover", "--budget", "2")
        if state["projects"][0]["scan_complete"]:
            break
    assert state["projects"][0]["scan_complete"] and not state["projects"][0]["scan_failures"]
    assert state["pending"] == 4 and state["skipped"] == 1
    preview = call("preview")
    assert "RAW_" not in json.dumps(preview) and preview["total"] == 5
    reject(home, "imports", "batch", "--project", project, "--host", "untrusted")
    seen = set()
    for n in range(2):
        batch = call("batch", "--host", host, "--limit", "2")
        assert not batch["remote"] and 0 < batch["estimated_tokens"] <= 2048
        assert len(batch["items"]) == 2
        value = dict(batch=batch["batch"], items=[summarize(i) for i in batch["items"]])
        if n == 0:
            copied = dict(value["items"][0], summary=batch["items"][0]["text"])
            # Direct quotation must fail before host output can enter the vault.
            body = json.dumps(dict(value, items=[copied, value["items"][1]]))
            reject(home, "imports", "submit", data=body, contains="归纳")
            assert not ids(overview(home))
        data = json.dumps(value)
        committed = cli(home, "imports", "submit", data=data)
        assert cli(home, "imports", "submit", data=data) == committed
        assert committed["created"] == 2
        seen.update(item["record"] for item in committed["items"])
    state = call("discover")
    assert state["done"] == 4 and state["pending"] == state["failed"] == 0
    assert not call("batch", "--host", host)["batch"]
    view = overview(home)
    assert len(seen) == 4 and ids(view) == seen and "RAW_" not in json.dumps(view)
    print(f"PASS {home.name} scan checkpoint, pause/resume, filter, host restriction, "
          "verbatim rejection, replay and repeat scan (4 records)", flush=True)


def add(home, kind, title, summary, links, scope=project):
    record = dict(project=scope, kind=kind, title=title, summary=summary, status="实验支持",
                  links=[dict(rel=rel, target=target) for rel, target in links])
    reply = cli(home, "research", "add", data=json.dumps(record))
    assert reply["created"]
    return reply["id"]


def merge_profiles(a, b, admin, url, password, proxy):
    exchange.Link.origin = urlsplit(url).netloc
    bridge = "http://127.0.0.1:" + str(proxy.server_port)
    Thread(target=proxy.serve_forever, daemon=True).start()

    def login(home, username, endpoint):
        cli(home, "sync", "login", "--server", endpoint, "--username", username,
            "--password-stdin", data=password+"\n")

    login(admin, "admin", url)
    invite = cli(admin, "admin", "invite")["invite"]
    conn = http.client.HTTPConnection(exchange.Link.origin, timeout=15)
    try:
        payload = dict(username="researcher", password=password, invite=invite)
        conn.request("POST", "/api/v1/auth/register", body=json.dumps(payload).encode(),
                     headers={"content-type": "application/json"})
        response = conn.getresponse()
        assert response.status in (200, 201)
        response.read()
    finally:
        conn.close()
    login(a, "researcher", url)
    login(b, "researcher", bridge)

    def sync(home):
        return cli(home, "exchange", "run", "--project", project, "--limit", "1")

    left, right = overview(a), overview(b)
    common = ids(left) & ids(right)
    assert len(common) == 2 and len(ids(left) | ids(right)) == 6
    assert {r["kind"] for r in left["records"] if r["id"] in common} == {"experiment", "evidence"}
    faster = next(r["id"] for r in left["records"] if r["title"] == "矩阵分块计时")
    timer = next(r["id"] for r in right["records"] if r["title"] == "基准计时器缺陷")
    claim = add(a, "claim", "矩阵分块提速结论", "初步基准显示提速 12%。", [("来源", faster)])
    plan = add(a, "decision", "矩阵分块上线决定", "按该次加速结果决定上线。", [("依赖", claim)])
    assert not overview(a)["review"]
    reject(a, "exchange", "run", "--project", project)
    for home in (a, b, admin):
        cli(home, "exchange", "allow", "--project", project)
    assert sync(a)["pushed"] == 6
    exchange.Link.fail_second_page = True
    reject(b, "exchange", "run", "--project", project, "--limit", "1", contains="冲突")
    assert cli(b, "exchange", "status")["projects"][0]["cursor"] == 1
    exchange.Link.fail_second_page = False
    assert sync(b)["pushed"] == 2
    assert sync(a)["pulled"] == 2
    combined = ids(left) | ids(right) | {claim, plan}
    for home in (a, b):
        merged = overview(home)
        assert ids(merged) == combined and not merged["missing"]
        assert merged["counts"] == {"records": 8, "experiments": 3, "failures": 2}
        failures = [r for r in merged["records"] if r["status"] == "失败"]
        assert len({r["fingerprint"] for r in failures}) == 1
        assert len({r["run"] for r in failures}) == 2
        for label in ("同内容", "同条件"):
            assert any(edge["rel"] == label and {edge["from"], edge["to"]} == {r["id"] for r in failures}
                       for edge in merged["edges"])
    print("PASS 2 independent histories, 2 shared events deduplicated, 2 identical-output "
          "failures preserved, 3 runs, transfer resumed after page 1", flush=True)

    fixed = add(b, "claim", "矩阵分块基准更正", "预热口径不一致，撤销原增益结论，需统一条件再测。",
                [("来源", timer), ("更正", claim)])
    assert sync(b)["pushed"] == 1 and sync(a)["pulled"] == 1
    for home in (a, b):
        corrected = overview(home)
        assert ids(corrected) == combined | {fixed}
        assert set(corrected["superseded"]) == {claim}
        assert set(corrected["review"]) == {claim, plan}
        assert not corrected["missing"]
        replay = sync(home)
        assert replay["pushed"] == replay["pulled"] == 0 and replay["cursor"] == 9
    print("PASS 9 shared summaries, correction retained old claim and marked "
          "dependent decision for review on both profiles, replay added zero", flush=True)

    reuse = add(a, "decision", "渲染矩阵分块复验", "沿用前一项目的计时修订后再设计对照实验。",
                [("复用", fixed)], other)
    reject(a, "exchange", "run", "--project", other)
    assert sync(a)["pushed"] == 0
    hits = cli(a, "recall", "矩阵分块")
    assert hits["team_error"] is None
    by_id = {item["id"]: item for item in hits["items"]}
    assert {fixed, claim, plan, reuse} <= by_id.keys()
    assert by_id[claim]["superseded"] and by_id[plan]["review"] and not by_id[fixed]["review"]
    assert all(any(i in warning for warning in hits["warnings"]) for i in (claim, plan))
    local = cli(a, "recall", "矩阵分块", "--project", other, "--local-only")
    assert [item["id"] for item in local["items"]] == [reuse]
    assert not cli(b, "recall", "矩阵分块", "--project", other)["items"]
    assert exchange.Link.index_requests and all(
        set(q) <= {"after", "epoch", "until", "limit"} for q in exchange.Link.index_requests)
    assert sync(admin)["cursor"] == 0 and not ids(overview(admin))
    assert not flow.PROMPTS
    audit = json.dumps(cli(admin, "admin", "audit"), ensure_ascii=False)
    assert not any(word in audit for word in (project, other, fixed, "RAW_", "矩阵分块"))
    print("PASS scoped and cross-project recall, correction warnings, local-only second "
          "project, administrator isolation and no model calls", flush=True)
    return combined | {fixed}


def run(work):
    a, b, admin = (work / name for name in ("A", "B", "admin"))
    for home in (a, b, admin):
        cli(home, "init")
    for home in (a, b):
        source = work / ("source-" + home.name)
        fixture(source, home.name)
        import_sources(home, source)

    container = []
    original = flow.docker

    def docker(*args):
        output = original(*args)
        if args[0] == "run":
            container.append(output)
        return output

    flow.docker = docker
    with flow.server() as (url, password), exchange.Bridge(("127.0.0.1", 0), exchange.Link) as proxy:
        authorized = merge_profiles(a, b, admin, url, password, proxy)
        # Check the database directly to catch accidental writes via a second channel.
        assert len(container) == 1

        def sql(statement):
            return docker("exec", container[0], "psql", "-U", "postgres", "-At",
                          "-v", "ON_ERROR_STOP=1", "-c", statement)

        assert set(sql("SELECT record_id FROM private_records").splitlines()) == authorized
        assert sql("""SELECT count(*) FROM private_records
                      WHERE record::text LIKE '%RAW\\_%' ESCAPE '\\'
                         OR record::text LIKE '%[private]%'
                         OR record::text LIKE '%source-A%'
                         OR record::text LIKE '%source-B%'
                         OR record->>'project' <> 'synthetic-kernel'""") == "0"
        assert sql("""SELECT (SELECT count(*) FROM submissions) + (SELECT count(*) FROM revisions)
                           + (SELECT count(*) FROM private_revisions) + (SELECT count(*) FROM private_objects)
                           + (SELECT count(*) FROM private_chunks) + (SELECT count(*) FROM model_calls)""") == "0"
        print("PASS PostgreSQL contains exactly the 9 authorized record IDs, "
              "no raw markers, uploads, team drafts, revisions or model usage", flush=True)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("This verification script requires assertions enabled")
    workspace = flow.ROOT / "artifacts"
    workspace.mkdir(exist_ok=True)
    with TemporaryDirectory(prefix="history-", dir=workspace) as temp:
        work = Path(temp)
        for binary in ("zhifu", "zhifu-server"):
            shutil.copy2(flow.BIN/(binary+flow.EXT), work)
        flow.BIN = work
        run(work)
