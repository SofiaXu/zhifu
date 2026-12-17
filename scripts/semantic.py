"""Isolated optional local embeddings. Embedded into the Rust CLI, no remote inference."""
import hashlib
import json
from pathlib import Path
import sqlite3
import sys
import tempfile
from urllib.request import urlopen

REVISION = "614241f622f53c4eeff9890bdc4f31cfecc418b3"
MODEL = "model_qint8_avx512_vnni.onnx"
FILES = {
    "tokenizer.json": "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
    MODEL: "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
}


def check(directory, install):
    for name, expected in FILES.items():
        path = directory / name
        if path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == expected:
            continue
        if not install:
            raise ValueError("missing or modified model")
        directory.mkdir(parents=True, exist_ok=True)
        url = f"https://huggingface.co/intfloat/multilingual-e5-small/resolve/{REVISION}/onnx/{name}"
        with urlopen(url, timeout=90) as response:
            data = response.read(130_000_000)
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError("model digest mismatch")
        with tempfile.NamedTemporaryFile(dir=directory, delete=False) as f:
            f.write(data)
        Path(f.name).replace(path)


def run(home, op):
    import numpy as np
    from onnxruntime import InferenceSession, SessionOptions
    from tokenizers import Tokenizer
    directory = home / "models/e5"
    check(directory, op == "install")
    options = SessionOptions()
    options.intra_op_num_threads = 2
    session = InferenceSession(str(directory / MODEL), sess_options=options, providers=["CPUExecutionProvider"])
    tokenizer = Tokenizer.from_file(str(directory / "tokenizer.json"))
    tokenizer.enable_padding(pad_id=1, pad_token="<pad>")
    tokenizer.enable_truncation(max_length=512)

    def embed(texts):
        batch = tokenizer.encode_batch(texts)
        mask = np.asarray([x.attention_mask for x in batch], dtype=np.int64)
        feeds = {"input_ids": np.asarray([x.ids for x in batch], dtype=np.int64),
                 "attention_mask": mask, "token_type_ids": np.zeros_like(mask)}
        states = session.run(None, {i.name: feeds[i.name] for i in session.get_inputs()})[0]
        pooled = (states * mask[..., None]).sum(axis=1) / mask.sum(axis=1, keepdims=True)
        return (pooled / np.linalg.norm(pooled, axis=1, keepdims=True)).astype("<f4")

    if op != "score":
        test = embed(["query: 知府"])
        if test.shape != (1, 384) or not np.isfinite(test).all():
            raise ValueError("invalid embedding")
        return {"model": "intfloat/multilingual-e5-small", "revision": REVISION, "dimensions": 384}
    data = json.load(sys.stdin)
    query = embed(["query: " + data["query"]])[0]
    scores, pending = [], []
    cache = home / "index/semantic.sqlite"
    with sqlite3.connect(cache) as db:
        db.execute("CREATE TABLE IF NOT EXISTS vectors (key TEXT PRIMARY KEY, embedding BLOB NOT NULL)")
        for i, (persistent, text) in enumerate(data["passages"]):
            key = hashlib.sha256((REVISION + text).encode()).hexdigest() if persistent else None
            cached = db.execute("select embedding from vectors where key=?", (key,)).fetchone() if key else None
            if cached and len(cached[0]) == 384 * 4:
                scores.append(float(query @ np.frombuffer(cached[0], dtype="<f4")))
            else:
                pending.append((i, key, text))
                scores.append(0.0)
        for offset in range(0, len(pending), 12):
            group = pending[offset:offset+12]
            vectors = embed(["passage: " + text for _, _, text in group])
            for vector, (i, key, _) in zip(vectors, group):
                if key:
                    db.execute("insert or replace into vectors values (?,?)", (key, vector.tobytes()))
                scores[i] = float(query @ vector)
            db.commit()
    return scores


if __name__ == "__main__":
    print(json.dumps(run(Path(sys.argv[1]), sys.argv[2]), allow_nan=False))
