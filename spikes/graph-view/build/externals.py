"""The library items that the project uses, with their own names: externals.py TREE INDEX.scip SEMILLA TYPEDEFS.json OUT.json

OUT has
  "symbols": {symbol: [path, line, first byte, name, signature]}   the definition of each name with no definition in the index
  "names":   {path: [[line, first byte, last byte, symbol, is definition], ...]}   the names in the text of the library items
  "types":   {path: {"local N": "let x: T"}}
  "items":   [[path, kind, name, first line, line of the name, last line, first byte of the file, last byte, owner kind, owner name, impl header], ...]
A path outside the tree is absolute."""
import bisect
import collections
import json
import multiprocessing
import re
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from analyzer import Analyzer  # noqa: E402
from scip import names  # noqa: E402

TREE, BINARY, OUT = Path(sys.argv[1]).resolve(), sys.argv[3], Path(sys.argv[5])
ITEMS = {"FN": "().", "STRUCT": "#", "ENUM": "#", "UNION": "#", "TRAIT": "#", "TYPE_ALIAS": "#", "CONST": ".", "STATIC": ".", "MACRO_RULES": "!", "MACRO_DEF": "!"}
FENCE = re.compile(r"```rust\n(.*?)\n```", re.S)


def show(path):
    return str(path.relative_to(TREE)) if path.is_relative_to(TREE) else str(path)


def owner_of(entries, kids, raw, k):
    """The kind and the name of the type or the trait that holds an item, and the header of its `impl`."""
    up = entries[k]["parent"]
    while up is not None and entries[up]["kind"] not in ("IMPL", "TRAIT", "FN"):
        up = entries[up]["parent"]
    if up is None or entries[up]["kind"] == "FN":
        return None, None, ""
    if entries[up]["kind"] == "TRAIT":
        name = next(j for j in kids[up] if entries[j]["kind"] == "NAME")
        return "trait", raw[entries[name]["start"]:entries[name]["end"]].decode(), ""
    types = [j for j in kids[up] if entries[j]["kind"].endswith("_TYPE")]
    body = next(entries[j]["start"] for j in kids[up] if entries[j]["kind"] == "ASSOC_ITEM_LIST")
    first = next(entries[j]["start"] for j in kids[up] if entries[j]["kind"] == "IMPL_KW")
    text = raw[entries[types[-1]]["start"]:entries[types[-1]]["end"]].decode()
    return "impl", re.sub(r"<.*", "", text, flags=re.S).split("::")[-1].strip() or text, " ".join(raw[first:body].decode().split())


def syntax(path):
    """The items of a file as (first byte, last byte, kind, start of the name, owner), and its names as (start, end, is a pattern)."""
    raw = Path(path).read_bytes()
    entries = json.loads(subprocess.run([BINARY, "intent", "syntax"], input=raw, capture_output=True, check=True, timeout=120).stdout)
    items, words, kids = [], [], collections.defaultdict(list)
    for k, e in enumerate(entries):
        kids[e["parent"]].append(k)
    for e in entries:
        up = entries[e["parent"]] if e["parent"] is not None else None
        if e["kind"] == "NAME" and up["kind"] in ITEMS:
            items.append((up["start"], up["end"], up["kind"], e["start"], owner_of(entries, kids, raw, e["parent"])))
        elif e["kind"] == "IDENT":
            over = entries[up["parent"]] if up["parent"] is not None else up
            words.append((e["start"], e["end"], up["kind"] == "NAME" and over["kind"] == "IDENT_PAT"))
    return path, items, words


def signature(hover):
    """The text of a name: the last part of the code block, with no comment."""
    blocks = FENCE.findall(hover["contents"]["value"]) if hover else []
    if not blocks:
        return ""
    text = re.sub(r"\s*//[^\n]*", "", blocks[1] if len(blocks) > 1 else blocks[0])
    return re.sub(r"^(?:unsafe )?(?:impl|pub (?:unsafe )?trait|trait)\b[^\n]*\n(?=\s*(?:pub|fn|const|unsafe|async|type|extern))", "", text).strip()


def comment(hover):
    """The documentation in a hover: the parts after the code and after the values of the type parameters."""
    parts = (hover["contents"]["value"] if hover else "").split("\n\n---\n\n")[1:]
    while parts and re.match(r"\s*(?:`[^`]+` = |size = |align = |offset = )", parts[0]):
        parts.pop(0)
    return parts[0].strip() if parts else ""


occurrences, _ = names(sys.argv[2])
known = {s for *_, s, definition in occurrences if definition}
places, lines = collections.defaultdict(list), {}
for path, line, a, b, symbol, _ in occurrences:
    if symbol in known or symbol.startswith("local ") or symbol.endswith("/") or len(places[symbol]) > 60:
        continue
    raw = lines.setdefault(path, (TREE / path).read_bytes().split(b"\n"))[line - 1][a:b].decode(errors="ignore")
    if re.fullmatch(r"\w+", raw.strip("!")) and raw not in ("self", "Self", "crate", "super"):
        places[symbol].append((TREE / path, line, a, raw.strip("!")))
places = {s: x for s, x in places.items() if x}
server = Analyzer(TREE)
tries = [(s, p) for s, found in places.items() for p in found[:: max(1, len(found) // 4)][:4]]   # `x.into()` goes to the `from` of its own types: ask at some places
docs = {}
symbols, by_place, other = {}, {}, collections.defaultdict(set)
for (symbol, (*_, word)), links in zip(tries, server.ask("definition", [p[:3] for _, p in tries])):
    for link in links or []:
        path, line, first, name = server.target(link)
        if name == word and symbol not in symbols:
            symbols[symbol] = [show(path), line, first, name, ""]
            by_place.setdefault((show(path), line, first), symbol)
        elif name != word:
            other[symbol].add((show(path), line, first))
for symbol, found in other.items():   # a `derive` makes the method: its one place is the derive
    if symbol not in symbols and len(found) == 1:
        symbols[symbol] = [*next(iter(found)), places[symbol][0][3], ""]
hovers = server.ask("hover", [found[0][:3] for found in places.values()])
for (symbol, found), hover in zip(places.items(), hovers):
    symbols.setdefault(symbol, [None, 0, 0, found[0][3], ""])[4] = signature(hover)
    docs[symbol] = comment(hover)
print(f"{len(symbols)} symbols, {sum(x[0] is None for x in symbols.values())} with no definition of the same name")

library = {tuple(x[:3]) for x in symbols.values() if x[0] and x[0].startswith("/")}
library |= {tuple(t[1:4]) for x in json.loads(Path(sys.argv[4]).read_text()).values() for y in x.values() for t in y if t[1].startswith("/")}
parsed = {}


def parse(paths):
    fresh = sorted(set(paths) - set(parsed))
    with ProcessPoolExecutor(6, mp_context=multiprocessing.get_context("fork")) as pool:
        for path, items, words in pool.map(syntax, fresh, chunksize=4):
            raw = Path(path).read_bytes()
            parsed[path] = (items, words, [0] + [k + 1 for k, ch in enumerate(raw) if ch == 10], raw)


def around(path, line, first):
    """The innermost item with a place."""
    items, _, starts, _ = parsed[path]
    at = starts[line - 1] + first
    return min((x for x in items if x[0] <= at < x[1]), key=lambda x: x[1] - x[0], default=None)


def suffix(path, line, first):
    items, _, starts, _ = parsed[path]
    return next((ITEMS[k] for _, _, k, name, _ in items if name == starts[line - 1] + first), ".")


parse({p for p, *_ in library})
wanted = set()
for path, line, first in library:   # the names in the text of each item that the project uses
    item = around(path, line, first)
    if item:
        _, words, starts, _ = parsed[path]
        for a, b, binds in words:
            if item[0] <= a < item[1]:
                row = bisect.bisect_right(starts, a)
                wanted.add((path, row, a - starts[row - 1], b - starts[row - 1], binds))
wanted = sorted(wanted)
print(f"{len(library)} library places in {len(parsed)} files, {len(wanted)} names in their text", flush=True)
answers = server.ask("definition", [(Path(p), line, a) for p, line, a, *_ in wanted])
targets = []
for links in answers:
    found = [server.target(x) for x in links or []]
    targets.append([(show(p), line, first, name) for p, line, first, name in found])
parse({t[0] for found in targets for t in found if t[0].startswith("/")})
out, local, types = collections.defaultdict(list), {}, collections.defaultdict(dict)
for (path, line, a, b, binds), found in zip(wanted, targets):
    word = parsed[path][3][parsed[path][2][line - 1] + a:parsed[path][2][line - 1] + b].decode()
    target = next((t for t in found if t[3] == word), None)
    if not target:
        continue
    place, item = target[:3], around(path, line, a)
    own = around(*place) if place[0] == path else None
    is_name = place[0].startswith("/") and parsed[place[0]][2][place[1] - 1] + place[2]
    if item and own == item and is_name != item[3] and suffix(*place) == "." and item[2] == "FN":   # a variable or a parameter of the same function
        number = local.setdefault(place, len(local))
        out[path].append([line, a, b, f"local {number}", place == (path, line, a)])
        continue
    if place not in by_place:
        by_place[place] = f"library {place[0]}/{place[1]}/{place[2]} {word}{suffix(*place) if place[0].startswith('/') else '.'}"
        symbols[by_place[place]] = [*place, word, ""]
    if place != (path, line, a):
        out[path].append([line, a, b, by_place[place], False])
for (path, *place), number in local.items():
    types[path][f"local {number}"] = place
order = [(p, n, place) for p, x in types.items() for n, place in x.items()]
for (path, number, _), hover in zip(order, server.ask("hover", [(Path(p), *place) for p, _, place in order])):
    types[path][number] = signature(hover)
level2 = [s for s, x in symbols.items() if not x[4] and x[0]]
for symbol, hover in zip(level2, server.ask("hover", [(TREE / symbols[s][0], *symbols[s][1:3]) for s in level2])):
    symbols[symbol][4] = signature(hover)
server.close()
print(f"{len(symbols)} symbols in {len({x[0] for x in symbols.values()})} files, {sum(map(len, out.values()))} names in library text, {len(local)} variables")
items = {}


def add_item(path, item):
    first, last, kind, name, (owner_kind, owner, header) = item
    _, _, starts, raw = parsed[path]
    row = lambda at: bisect.bisect_right(starts, at)
    label = re.match(rb"(?:r#)?(\w+)", raw[name:name + 200])[1].decode()
    items[path, name] = [path, kind, label, row(first), row(name), row(last - 1), first, last, owner_kind, owner, header]
    if owner:   # the type or the trait of a method, when its definition is in the same file
        mine = next((x for x in parsed[path][0] if x[2] in ("STRUCT", "ENUM", "UNION", "TRAIT") and re.match(rb"\w+", raw[x[3]:x[3] + 200])[0].decode() == owner), None)
        if mine and (path, mine[3]) not in items:
            add_item(path, mine)


for path, line, first in {tuple(x[:3]) for x in symbols.values() if x[0] and x[0].startswith("/")} | library:
    item = around(path, line, first)
    if item and (path, item[3]) not in items:
        add_item(path, item)
print(f"{len(items)} library items: {collections.Counter(x[1] for x in items.values()).most_common()}; {sum(x[0] is None for x in symbols.values())} names with no place")
OUT.write_text(json.dumps({"symbols": symbols, "names": out, "types": types, "items": list(items.values()), "docs": {s: text for s, text in docs.items() if text}}, separators=(",", ":")))
