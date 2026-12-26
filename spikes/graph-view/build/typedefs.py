"""Ask rust-analyzer for the definition of the type of each local name: typedefs.py TREE INDEX.scip OUT.json

OUT has {"path": {"local symbol": [[type name, path, line, first byte], ...]}}. A path outside the tree is absolute."""
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from analyzer import Analyzer  # noqa: E402
from scip import names  # noqa: E402

TREE, OUT = Path(sys.argv[1]).resolve(), Path(sys.argv[3])
occurrences, signatures = names(sys.argv[2])
NAMED = re.compile(r"[A-Z]\w*[a-z]")   # the text of the type has the name of a type
wanted = [(path, symbol, line, a) for path, line, a, b, symbol, definition in occurrences
          if definition and symbol.startswith("local ") and NAMED.search(signatures.get((path, symbol), "").partition(":")[2])]
server = Analyzer(TREE)
found, seen = {}, {}
for (path, symbol, *_), links in zip(wanted, server.ask("typeDefinition", [(TREE / p, line, a) for p, _, line, a in wanted])):
    mine = []
    for link in links or []:
        key = (link["targetUri"], link["targetSelectionRange"]["start"]["line"], link["targetSelectionRange"]["start"]["character"])
        if key not in seen:
            where, line, first, name = server.target(link)
            seen[key] = [name, str(where.relative_to(TREE)) if where.is_relative_to(TREE) else str(where), line, first]
        mine.append(seen[key])
    found.setdefault(path, {})[symbol] = mine
print(f"{len(wanted)} names, {len(seen)} types, {sum(x[1].startswith('/') for x in seen.values())} of them in a library")
OUT.write_text(json.dumps(found, separators=(",", ":")))
server.close()
