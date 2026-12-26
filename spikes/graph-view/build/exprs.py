"""Ask rust-analyzer for the type of a value before and after each call with no argument, and of each format macro: exprs.py TREE REVIEW.json SEMILLA OUT.json new|old

The new tree gets the types of each Rust file of the project. The old tree gets the types of the files with a removed line.

OUT has {"path": [[start, end, type], ...]} with byte offsets."""
import json
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import flow  # noqa: E402
from analyzer import Analyzer  # noqa: E402

TREE, OUT = Path(sys.argv[1]).resolve(), Path(sys.argv[4])


def spans(path):
    f = flow.File((TREE / path).read_text(), sys.argv[3])
    found = set()
    for n in f.nodes:
        if n.kind == "METHOD_CALL_EXPR" and not flow.args_of(n):
            found |= {(n.start, n.end), (n.kids[0].start, n.kids[0].end)}
        elif n.kind == "MACRO_EXPR" and any(k.kind == "STRING" for k in (flow.child(flow.child(n, "MACRO_CALL"), "TOKEN_TREE") or n).kids):
            found.add((n.start, n.end))
    return path, [(a, b, *f.column(a), *f.column(b)) for a, b in sorted(found)]


if __name__ == "__main__":
    review = json.loads(Path(sys.argv[2]).read_text())
    if sys.argv[5] == "new":
        named = {item["new"]["file"] for item in review["projects"]["1"]["items"] if item.get("new")}
    else:
        named = {line["file"] for s in review["statements"] for line in s["lines"] if line["kind"] == "code" and line["side"] == "old"}
    paths = sorted(p for p in named if p.endswith(".rs") and (TREE / p).is_file())
    with ProcessPoolExecutor(6) as pool:
        places = [(path, *x) for path, found in pool.map(spans, paths, chunksize=4) for x in found]
    print(len(places), "expressions", flush=True)
    if not places:
        sys.exit(OUT.write_text("{}") and 0)
    server, out = Analyzer(TREE), {}
    for (path, a, b, *_), text in zip(places, server.types([(TREE / p, l1, c1, l2, c2) for p, _, _, l1, c1, l2, c2 in places])):
        if text:
            out.setdefault(path, []).append([a, b, text])
    OUT.write_text(json.dumps(out, separators=(",", ":")))
    server.close()
