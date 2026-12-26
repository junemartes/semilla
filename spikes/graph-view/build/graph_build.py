"""Build the data of the graph view from the review data of one pull request.

Usage: graph_build.py REVIEW.json SOURCE_TREE OUT_DIR INDEX.scip SEMILLA_BINARY OLD_TREE TITLE
OUT_DIR has the answers of rust-analyzer: exprs.json, exprs_old.json, typedefs.json and externals.json.
The output is OUT_DIR/graph/index.json (structure, changed code, call edges) and one
OUT_DIR/graph/fN.json for each source file (the text of the members that have no change).
"""
import bisect
import collections
import difflib
import html
import json
import multiprocessing
import pickle
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor  # noqa: E402

from flow import CLOSER, File, PER_ITEM  # noqa: E402
from layout import Layout, flat, lex, tree  # noqa: E402
from relate import file_relations, groups as cluster  # noqa: E402
from sametype import Types  # noqa: E402
from scip import names  # noqa: E402

data = json.loads(Path(sys.argv[1]).read_text())
SRC, OUT = Path(sys.argv[2]), Path(sys.argv[3]) / "graph"
OUT.mkdir(parents=True, exist_ok=True)
COLS = 42
LAYOUT = Layout(COLS)
TYPES = {"struct", "enum", "trait", "impl"}
SKIP = {"field", "variant", "use", "extern_crate", "mod"}
PLAIN, ADD, DEL, NOTE, MOVED = 0, 1, 2, 3, 4
statements = data["statements"]
items = data["projects"]["1"]["items"]


OLD = Path(sys.argv[6])


def cached(name, inputs, make):
    """Keep a slow result until one of its input files changes."""
    store, stamp = OUT / ".." / (name + ".pickle"), [Path(i).stat().st_mtime_ns for i in inputs]
    if store.is_file():
        old_stamp, value = pickle.loads(store.read_bytes())
        if old_stamp == stamp:
            return value
    value = make()
    store.write_bytes(pickle.dumps((stamp, value)))
    return value


def side(item):
    return item.get("new") or item.get("old")


def in_library(path):
    """A file of a library has an absolute path."""
    return path.startswith("/")


def library_path(path):
    """`core/src/option.rs`, or `serde_json-1.0.154/src/lib.rs`."""
    return re.sub(r"^.*?/(?:rust/library|registry/src/[^/]+|git/checkouts)/", "", path)


def region_of(path):
    parts = path.split("/")
    if in_library(path):
        return library_path(path).split("/")[0]
    if parts[0] == "crates" and len(parts) > 2:
        return parts[1]
    return parts[0] if len(parts) > 1 else "(root)"


def lay_line(text, level):
    """Lay out one Rust line when the pass keeps its text exactly. Else keep the line whole."""
    body = text.strip()
    if not body or body.startswith("//") or body.count('"') % 2 or flat(tree(lex(body))) != body:
        return [(level, body)]
    return LAYOUT.lay(tree(lex(body)), level)


def lay_block(lines, rust=True):
    """Lay out source lines. Return (source index, indent level, text) rows."""
    filled = [l for l in lines if l.strip()]
    base = min((len(l) - len(l.lstrip()) for l in filled[1:]), default=0) if len(filled) > 1 else 0
    base = min(base, len(filled[0]) - len(filled[0].lstrip())) if filled and filled[0][:1] == " " else base
    out, stack = [], []
    for n, src in enumerate(lines):
        if not src.strip():
            out.append((n, 0, ""))
            continue
        level = max(0, (len(src) - len(src.lstrip()) - base) // 4)
        if not rust:
            out.append((n, level, src.strip()))
            continue
        while stack and level <= stack[-1][0]:
            stack.pop()
        shift = stack[-1][1] if stack else 0
        rows = lay_line(src, level + shift)
        if src.rstrip()[-1:] in ("(", "[", "{") and rows[-1][0] > level + shift:
            stack.append((level, rows[-1][0] - level))
        out += [(n, ind, text) for ind, text in rows]
    return out


def paint(rows, source, ranges, tag, links=()):
    """Escape the rows of one source line. Mark the changed ranges and the names that have a definition."""
    texts = [text for _, _, text in rows]
    solid = [k for k, ch in enumerate(source) if ch > " "]
    stream = [(li, ci) for li, text in enumerate(texts) for ci, ch in enumerate(text) if ch > " "]
    marks = [[[False, None] for _ in text] for text in texts]
    for a, b in ranges or []:
        for k in range(sum(1 for x in solid if x < a), min(sum(1 for x in solid if x < b), len(stream))):
            marks[stream[k][0]][stream[k][1]][0] = True
    for a, b, target in links:
        for k in range(sum(1 for x in solid if x < a), min(sum(1 for x in solid if x < b), len(stream))):
            marks[stream[k][0]][stream[k][1]][1] = target
    out = []
    for text, row in zip(texts, marks):
        for k in range(1, len(row) - 1):   # a space between two changed words is changed
            if text[k] == " " and row[k - 1][0] and row[k + 1][0]:
                row[k][0] = True
        body, at = "", 0
        while at < len(text):
            end = at
            while end < len(text) and row[end] == row[at]:
                end += 1
            piece = html.escape(text[at:end], quote=False)
            changed, target = row[at]
            if target is not None:
                piece = f"<a {target}>{piece}</a>"
            body += f"<{tag}>{piece}</{tag}>" if changed else piece
            at = end
        out.append(body)
    return out


# ---- structure: regions, files, nodes, members -------------------------------------------
files, file_index = [], {}
nodes, members = [], []


def file_id(path):
    if path not in file_index:
        file_index[path] = len(files)
        files.append({"p": path, "r": region_of(path), "nodes": [], "c": 0})
    return file_index[path]


def new_node(path, kind, name, line=0):
    nodes.append({"f": file_id(path), "k": kind, "n": name, "l": line, "m": [], "c": 0, "st": set()})
    files[file_id(path)]["nodes"].append(len(nodes) - 1)
    return len(nodes) - 1


def new_member(node, kind, name, path, line=0, end=0, group="", status="same"):
    members.append({"o": node, "k": kind, "n": name, "f": file_id(path), "l": line, "e": end, "g": group, "c": 0, "st": set(),
                    "calls": [], "uses": [], "rows": None, "text": None, "s": status, "nl": line, "d": [0, 0, 0, 0], "flow": None})
    nodes[node]["m"].append(len(members) - 1)
    return len(members) - 1


by_file = collections.defaultdict(list)
for item in items:
    by_file[side(item)["file"]].append(item)
crate_types = collections.defaultdict(list)
item_member, item_node, file_mod, node_other = {}, {}, {}, {}
pending_impls = []
for path in sorted(by_file):
    in_file = {side(i)["id"]: i for i in by_file[path]}
    local = {}
    for item in sorted(by_file[path], key=lambda i: side(i)["line"]):
        s = side(item)
        if s["kind"] in ("struct", "enum", "trait"):
            node = new_node(path, s["kind"], s["name"].split(" ", 1)[1], s["line"])
            item_node[(path, s["id"])] = node
            local[s["name"].split(" ", 1)[1]] = node
            crate_types[(region_of(path), s["name"].split(" ", 1)[1])].append(node)
            item_member[(path, s["id"])] = new_member(node, "def", "definition", path, s["line"], s["end"], "", item["status"])
    for item in by_file[path]:
        s = side(item)
        if s["kind"] == "impl":
            pending_impls.append((path, s, local.get(s.get("target"))))
imports = collections.defaultdict(dict)
for item in items:
    for name, full in side(item).get("imports", []):
        imports[side(item)["file"]][name] = full
local_type = {(files[n["f"]]["p"], n["n"]): k for k, n in enumerate(nodes)}


def module_of(path):
    if "/src/" not in path:
        return None, []
    root, rest = path.split("/src/", 1)
    mods = rest[:-3].split("/")
    if mods[-1] in ("mod", "lib", "main"):
        mods = mods[:-1]
    return root + "/src", mods


def resolve_type(path, name, depth=0):
    """Follow the `use` items from a file to the file that defines the type."""
    if (path, name) in local_type:
        return local_type[(path, name)]
    full = imports[path].get(name)
    root, mods = module_of(path)
    if full is None or root is None or depth > 6:
        return None
    segs = full.split("::")
    if segs[0] == "crate":
        cur, segs = [], segs[1:]
    elif segs[0] == "self":
        cur, segs = mods, segs[1:]
    elif segs[0] == "super":
        cur = mods
        while segs and segs[0] == "super":
            cur, segs = cur[:-1], segs[1:]
    elif (SRC / "crates" / segs[0].replace("_", "-") / "src").is_dir():
        root, cur, segs = f"crates/{segs[0].replace('_', '-')}/src", [], segs[1:]
    else:
        return None
    if not segs:
        return None
    where = cur + segs[:-1]
    options = [f"{root}/{'/'.join(where)}.rs", f"{root}/{'/'.join(where)}/mod.rs"] if where else [f"{root}/lib.rs", f"{root}/main.rs"]
    for option in options:
        if option in by_file:
            return resolve_type(option, segs[-1], depth + 1)
    return None


merged = collections.Counter()
for path, s, local_node in pending_impls:
    same_crate = crate_types.get((region_of(path), s.get("target")), [])
    node = local_node
    how = "same file"
    if node is None:
        node, how = resolve_type(path, s.get("target") or ""), "imports"
    if node is None and len(same_crate) == 1:
        node, how = same_crate[0], "one name in the crate"
    if node is None:
        node, how = new_node(path, "impl", s["name"], s["line"]), "not found"
    merged[how] += 1
    item_node[(path, s["id"])] = node


def mod_node(path):
    if path not in file_mod:
        file_mod[path] = new_node(path, "mod", path.rsplit("/", 1)[-1])
    return file_mod[path]


for path in sorted(by_file):
    in_file = {side(i)["id"]: i for i in by_file[path]}
    for item in sorted(by_file[path], key=lambda i: side(i)["line"]):
        s = side(item)
        if s["kind"] in TYPES or s["kind"] in SKIP:
            continue
        owner, group, prefix, parent = None, "", "", s.get("parent")
        while parent is not None and parent in in_file:
            up = side(in_file[parent])
            if up["kind"] in TYPES and owner is None:
                owner = item_node.get((path, up["id"]))
                group = up["name"] if up["kind"] == "impl" else ""
            elif up["kind"] == "mod" and owner is None:
                prefix = up["name"].split(" ", 1)[-1] + " > " + prefix
            parent = up.get("parent")
        node = owner if owner is not None else mod_node(path)
        name = prefix + (s["name"].split(" ", 1)[1] if s["kind"] == "fn" else s["name"])
        m = new_member(node, s["kind"], name, path, s["line"], s["end"], group, item["status"])
        item_member[(path, s["id"])] = m
        if "function" in s:
            members[m]["text"] = s["function"]["text"]
            members[m]["l"] = s["function"]["first"]

# ---- the changed lines go to their members -----------------------------------------------
spans = collections.defaultdict(list)
for item in items:
    for which in ("new", "old"):
        s = item.get(which)
        if s:
            key = (s["file"], s["id"]) if which == "new" or "new" not in item else (item["new"]["file"], item["new"]["id"])
            spans[(s["file"], which)].append((s.get("function", {}).get("first", s["line"]), s["end"], s["kind"], key))


def member_at(path, which, line, text=""):
    """The member that holds one source line: the innermost item, or a member for the other lines."""
    best = None
    if text.lstrip().startswith(("//", "#[")) and not text.lstrip().startswith("//!"):
        inside = [x for x in spans.get((path, "old" if which == "old" else "new"), []) if x[0] <= line <= x[1]]
        inner = max((x for x in inside if x[2] not in ("field", "variant")), key=lambda x: x[0], default=None)   # a line above a field belongs to its type
        if inner is not None and inner[3] in item_member and inner[2] != "mod":
            return item_member[inner[3]]
        below = [x for x in spans.get((path, "old" if which == "old" else "new"), []) if 0 < x[0] - line <= 40 and x[3] in item_member]
        if below:
            return item_member[min(below, key=lambda x: x[0])[3]]
    for first, last, kind, key in spans.get((path, "old" if which == "old" else "new"), []):
        if first <= line <= last and (best is None or first >= best[0]):
            best = (first, last, kind, key)
    while best is not None:
        if best[3] in item_member:
            return item_member[best[3]]
        if best[3] in item_node:
            node = item_node[best[3]]
            if node not in node_other:
                node_other[node] = new_member(node, "other", "impl lines", path)
            return node_other[node]
        outer = [x for x in spans[(path, "old" if which == "old" else "new")] if x[0] <= best[0] and x[1] >= best[1] and x != best]
        best = max(outer, key=lambda x: x[0]) if outer else None
    if not path.endswith(".rs") and path not in file_mod:
        file_mod[path] = new_node(path, "file", path.rsplit("/", 1)[-1])
    node = mod_node(path) if path.endswith(".rs") else file_mod[path]
    if node not in node_other:
        node_other[node] = new_member(node, "other", "file lines" if path.endswith(".rs") else "changes", path)
    return node_other[node]


# ---- the items of the libraries that the project uses: externals.py asks rust-analyzer for them ----
EXTERNALS = OUT / ".." / "externals.json"
library = json.loads(EXTERNALS.read_text())
LIBRARY_KINDS = {"FN": "fn", "CONST": "const", "STATIC": "static", "TYPE_ALIAS": "type", "MACRO_RULES": "macro_rules", "MACRO_DEF": "macro_rules"}
library_node, library_member = {}, {}
for s in statements:   # the members for the other changed lines come first, so each item of the project keeps its number
    for line in s["lines"]:
        if line["kind"] == "code":
            member_at(line["file"], line["side"], line["line"], line["text"])
for path, kind, name, first, at, last, a, b, owner_kind, owner, header in sorted(library["items"], key=lambda x: (x[1] in LIBRARY_KINDS, x[0], x[4])):
    if kind not in LIBRARY_KINDS:
        node = library_node[path, name] = new_node(path, kind.lower(), name, at)
        m = new_member(node, "def", "definition", path, first, last)
    else:
        if owner and (path, owner) not in library_node:
            library_node[path, owner] = new_node(path, owner_kind, owner, at)
        node = library_node[path, owner] if owner else mod_node(path)
        m = new_member(node, LIBRARY_KINDS[kind], name if kind == "FN" else f"{LIBRARY_KINDS[kind]} {name}", path, first, last, header)
        if kind == "FN":
            members[m]["text"] = Path(path).read_bytes()[a:b].decode()
    members[m]["nl"] = at
    library_member[path, at, name] = m

# ---- symbols: rust-analyzer gives each name its definition --------------------------------
defined, references = {}, collections.defaultdict(list)
member_line = {(files[m["f"]]["p"], m["nl"]): k for k, m in enumerate(members) if m["nl"]}
named = collections.defaultdict(list)   # an item with attributes starts above the line of its name
for k, m in enumerate(members):
    if m["k"] != "fn" and m["nl"]:
        label = nodes[m["o"]]["n"] if m["k"] == "def" else m["n"].split(" ")[-1]
        named[(files[m["f"]]["p"], label)].append((m["nl"], m["e"], k))
each_item = collections.defaultdict(set)   # calls of a method of an iterator trait: such a method runs its closure for each item
occurrences, signatures = cached("names", [sys.argv[4], Path(__file__).parent / "scip.py"], lambda: names(sys.argv[4]))
own_names = collections.defaultdict(list)     # line -> the variables, and the names that the line defines
for path, line, first, last, symbol, definition in occurrences:
    if definition or symbol.startswith("local "):
        own_names[(path, line)].append((first, last, symbol, definition))
    if symbol.startswith("local "):
        continue
    if not definition and PER_ITEM.search(symbol):
        each_item[path].add((line, first))
    if definition:
        target = member_line.get((path, line))
        label = re.search(r"([\w]+)\W*$", symbol)
        if target is None and label and symbol.endswith(("#", ".", "!")):
            around = [x for x in named.get((path, label[1]), []) if x[0] <= line <= x[1]]
            if around and not re.search(r"#\w+\.$", symbol):   # a field is not the item
                target = max(around)[2]
        if target is not None and symbol.endswith(("().", "#", ".", "!")) and "[" not in symbol.rsplit("/", 1)[-1].split("]")[-1]:
            defined.setdefault(symbol, target)
    else:
        references[(path, line)].append((first, last, symbol))

alone = []   # a library name with no definition of its own: a method that a `derive` makes, or no place at all
same_name = {}   # the symbol of a crate that a test compiles again, to the symbol of the project
for symbol, (path, line, first, name, text) in library["symbols"].items():
    signatures[symbol] = signatures.get(symbol) or text
    if path is None:
        alone.append((symbol, name, None))
    elif in_library(path):
        if (path, line, name) in library_member:
            defined[symbol] = library_member[path, line, name]
        own_names[path, line].append((first, first + len(name.encode()), symbol, True))
    else:
        twin = next((s for a, _, s, definition in own_names.get((path, line), []) if definition and a == first and not s.startswith("local ")), None)
        if twin:
            same_name[symbol] = twin
        else:
            alone.append((symbol, name, (path, line)))
for found in references.values():
    found[:] = [(a, b, same_name.get(symbol, symbol)) for a, b, symbol in found]
for path, found in library["names"].items():
    for line, first, last, symbol, definition in found:
        if symbol.startswith("local "):
            own_names[path, line].append((first, last, symbol, definition))
        else:
            references[path, line].append((first, last, same_name.get(symbol, symbol)))
            if PER_ITEM.search(symbol):
                each_item[path].add((line, first))
for path, found in library["types"].items():
    signatures.update({(path, symbol): text for symbol, text in found.items()})


OWN_RESULT = re.compile(r"fn \w+<([^(]*)>\(\s*(?:mut )?self,?\s*\) -> (\w+)\b(?!<)")   # `fn collect<B>(self) -> B`: the caller chooses the type
chooses = {symbol for symbol, text in signatures.items() if isinstance(symbol, str) and text and (m := OWN_RESULT.search(" ".join(text.split()))) and re.search(rf"\b{m[2]}\b", m[1])}
chosen_at = collections.defaultdict(set)
for (path, line), found in references.items():
    chosen_at[path].update((line, first) for first, last, symbol in found if symbol in chooses)
IS_MATCH = re.compile(r"\{\s*(?:#\[[^\]]*\]\s*)*match \$\w+ \{\s*\$\w+[^=]*=> true,\s*_ => false,?\s*\}")   # the definition of `matches!`


def is_match(place):
    """True when the macro at a place is only `match a { b => true, _ => false }`."""
    path, line = place
    text = (Path(path) if in_library(path) else SRC / path).read_text().split("\n")[line - 1:line + 30]
    end = next((k for k, x in enumerate(text) if x == "}"), len(text))
    return bool(IS_MATCH.search("\n".join(text[:end])))


tests = {symbol for symbol, (path, line, *_) in library["symbols"].items() if symbol.endswith("!") and path and is_match((path, line))}
print("macros that are a question:", sorted(s.split("/")[-1] for s in tests))
asks_at = collections.defaultdict(set)
for (path, line), found in references.items():
    asks_at[path].update((line, first) for first, last, symbol in found if symbol in tests)
TYPES_NEW, TYPES_OLD = (json.loads((OUT / ".." / name).read_text()) for name in ("exprs.json", "exprs_old.json"))   # from exprs.py
KNOWN = Types(TYPES_NEW)
print("methods with a result of the caller's choice:", sorted({s.split("/")[-1] for s in chooses}))
module_at = collections.defaultdict(dict)   # path -> {(line, column) of a name: True when the name is a module}
for (path, line), found in references.items():
    for first, last, symbol in found:
        module_at[path][line, first] = symbol.endswith("/")


def kinds_of(answers, path):
    return {(a, b): text for a, b, text in answers.get(path, [])}


def parse(path):
    one = File((SRC / path).read_text(), sys.argv[5], each_item.get(path, frozenset()), module_at.get(path), kinds_of(TYPES_NEW, path), KNOWN, chosen_at.get(path, frozenset()), asks_at.get(path, frozenset()))
    flows = {line: one.flow(line) for line in one.functions}
    one.syntax_marks()
    return path, (flows, one.captures(), (*one.signs(), one.formats(), one.types()))


def parse_old(path):
    """The marks of the old text. A deleted line shows the same signs as a new line."""
    one = File((OLD / path).read_text(), sys.argv[5], kinds=kinds_of(TYPES_OLD, path), types=KNOWN)
    one.syntax_marks()
    one.old_marks()
    return path, (*one.signs(), one.formats(), one.types())


def parse_all():
    with ProcessPoolExecutor(6, mp_context=multiprocessing.get_context("fork")) as pool:
        return dict(pool.map(parse, [p for p in rust_files if (SRC / p).is_file()], chunksize=4))


def parse_all_old():
    changed = sorted({l["file"] for s in statements for l in s["lines"] if l["kind"] == "code" and l["side"] == "old" and l["file"].endswith(".rs")})
    with ProcessPoolExecutor(6, mp_context=multiprocessing.get_context("fork")) as pool:
        return dict(pool.map(parse_old, [p for p in changed if (OLD / p).is_file()], chunksize=4))


rust_files = sorted({files[m["f"]]["p"] for m in members if m["k"] == "fn"})
inputs = [Path(__file__).parent / "flow.py", Path(__file__).parent / "sametype.py", OUT / ".." / "exprs.json", OUT / ".." / "exprs_old.json", sys.argv[1], sys.argv[4], EXTERNALS]
parsed, parsed_old = cached("flows", inputs, parse_all), cached("flows_old", inputs, parse_all_old)
# A macro takes a format string at argument N when, in each call of the project, the places in it match the arguments after it.
agrees = collections.defaultdict(lambda: [0, 0])
for found in [x[2] for path, x in parsed.items() if not in_library(path)]:
    for name, number, places, after, *_ in found[2]:
        agrees[name, number][places != after] += 1
        agrees[name, number].append(places > 0) if places == after and places else None
format_at = {key for key, (_, bad, *used) in agrees.items() if not bad and used}
print("format strings:", sorted(format_at))
for path, (_, captures, _) in parsed.items():   # the index does not have the names in a format string
    for line, first, last, (home, column) in captures:
        own = next((symbol for a, _, symbol, definition in own_names.get((path, home), []) if a == column and definition and symbol.startswith("local ")), None)
        if own:
            own_names[(path, line)].append((first, last, own, False))

# a part is a field, a variant, or an other name with its definition inside a member
lines_of = collections.defaultdict(list)
for k, m in enumerate(members):
    if m["nl"]:
        lines_of[files[m["f"]]["p"]].append((m["l"], m["e"], k))
parts, part_id = [], {}
for (path, line), found in own_names.items():
    for first, last, symbol, definition in found:
        if definition and not symbol.startswith("local ") and symbol not in defined and symbol not in part_id and symbol.endswith((".", "#", "!")):
            around = [x for x in lines_of[path] if x[0] <= line <= x[1]]
            if around:
                part_id[symbol] = len(parts)
                parts.append([re.search(r"(\w*)\W*$", symbol)[1], signatures.get(symbol, ""), max(around)[2], set(), symbol, (path, line)])
for symbol, name, place in alone:
    around = [x for x in lines_of[place[0]] if x[0] <= place[1] <= x[1]] if place else []
    part_id[symbol] = len(parts)
    parts.append([name, signatures.get(symbol, ""), max(around)[2] if around else None, set(), symbol, place])


def links_at(path, line, text):
    """The names of one source line as character ranges, with the attributes of the link: `v` is a variable, `f` is a
    part, `data-go` is the member with the definition, `e` is a name of a library, and `d` marks the definition."""
    raw, cut, out = text.encode(), len(text) - len(text.lstrip()), {}
    for first, last, symbol, definition in [(*x, False) for x in references.get((path, line), [])] + own_names.get((path, line), []):
        if not raw[first:last].strip():
            continue
        if symbol.startswith("local "):
            target = f"v={symbol[6:]}"
        elif symbol in defined:
            target = f"data-go={defined[symbol]}{far(defined[symbol])}"
        elif symbol in part_id:
            home = parts[part_id[symbol]][2]
            target = f"{'' if home is None else f'data-go={home} '}f={part_id[symbol]}{far(home)}"
        else:
            continue
        a, b = len(raw[:first].decode(errors="ignore")) - cut, len(raw[:last].decode(errors="ignore")) - cut
        if (a, b) not in out or target[0] == "v":   # `Point { x }` names a field and a variable: the variable goes first
            out[(a, b)] = target + (" d" if definition else "")
    return [(a, b, target) for (a, b), target in out.items()]


def far(m):
    return " e" if m is None or in_library(files[members[m]["f"]]["p"]) else ""


step_of = {s["number"]: s["intent_step"] for s in statements}
changes = collections.defaultdict(list)  # member -> [(statement, line record)]
total = 0
for s in statements:
    current, waiting = None, []
    for line in s["lines"]:
        if line["kind"] == "code":
            current = member_at(line["file"], line["side"], line["line"], line["text"])
            for note in waiting:
                changes[current].append((s["number"], note))
            waiting = []
            changes[current].append((s["number"], line))
            total += 1
        elif line["kind"] in ("note", "gap"):
            (changes[current] if current is not None else waiting).append((s["number"], line)) if current is not None else waiting.append(line)

def clean(text):
    """A note with its full text. The graph has no statement numbers, thus the number goes."""
    return re.sub(r" under \[\d+\]", "", text.strip())


def cut_ranges(line):
    cut = len(line["text"]) - len(line["text"].lstrip())
    return [[a - cut, b - cut] for a, b in line.get("changed", [])]


def old_rows(line, rust, base=0):
    if line["kind"] != "code":
        return [(NOTE, 0, html.escape(clean(line["text"])), 0)]
    laid = lay_block([line["text"].strip()], rust)
    level = (len(line["text"]) - len(line["text"].lstrip()) - base) // 4 if rust else 0
    return [(DEL, ind + max(0, level), body, 0) for (_, ind, _), body in zip(laid, paint(laid, line["text"].strip(), cut_ranges(line), "del"))]


def doc_start(source, line):
    """The first doc or attribute line directly above an item."""
    while line > 1 and source[line - 2].strip().startswith(("///", "#[", "//")):
        line -= 1
    return line


def whole_text(member):
    """The source lines of a member as (line, text), with the first line at the indent of the last."""
    path = files[member["f"]]["p"]
    if member["text"] is not None:
        full = [(member["l"] + k, text) for k, text in enumerate(member["text"].split("\n"))]
    elif member["k"] in ("def", "const", "static", "type", "macro_rules", "macro_call") and path.endswith(".rs") and (SRC / path).is_file() and member["s"] != "removed":
        source = (SRC / path).read_text().split("\n")
        full = [(n, source[n - 1]) for n in range(doc_start(source, member["l"]), member["e"] + 1)]
    else:
        return None
    return full


def indented(full):
    texts = [text for _, text in full]
    if len(full) > 1:
        texts[0] = " " * (len(full[-1][1]) - len(full[-1][1].lstrip())) + texts[0].lstrip()
    return texts


source_line = {}


def line_links(path, n, text):
    """Links of a line. The text of a function starts at its first token, thus use the file line."""
    if path not in source_line:
        source_line[path] = (SRC / path).read_text().split("\n") if (SRC / path).is_file() else []
    whole = source_line[path][n - 1] if n <= len(source_line[path]) else ""
    return links_at(path, n, whole) if whole.strip() == text.strip() else []


shown_total = 0
for m, records in changes.items():
    member = members[m]
    path = files[member["f"]]["p"]
    rust = path.endswith(".rs")
    before, after, pending, last = collections.defaultdict(list), collections.defaultdict(list), [], None
    new_lines, old_seen, notes_seen, flat_rows = {}, set(), set(), []
    for number, line in records:
        if line["kind"] == "code" and line["side"] == "old":
            if line["line"] not in old_seen:
                old_seen.add(line["line"])
                pending.append(line)
                flat_rows.append(line)
        elif line["kind"] == "code":
            before[line["line"]] += pending
            pending, last = [], line["line"]
            if line["line"] not in new_lines or line["side"] == "new":
                if line["line"] not in new_lines:
                    flat_rows.append(line)
                else:
                    flat_rows[flat_rows.index(new_lines[line["line"]])] = line
                new_lines[line["line"]] = line
        elif line["kind"] == "note" and clean(line["text"]) not in notes_seen:
            notes_seen.add(clean(line["text"]))
            (pending if pending or last is None else after[last]).append(line)
            flat_rows.append(line)
    added = sum(1 for l in new_lines.values() if l["side"] == "new")
    member["c"] = len(old_seen) + added
    member["st"] = {step_of[n] for n, l in records if l["kind"] == "code" and l["side"] != "both"} or {step_of[n] for n, _ in records}
    full = whole_text(member)
    rows, moved = [], 0
    if full is not None:
        known = {n for n, _ in full}
        lost = sorted((n, l["text"]) for n, l in new_lines.items() if n not in known and l["side"] == "new")
        full = sorted(full + lost)
        texts = indented(full)
        filled = [x for x in texts if x.strip()]
        base = min(len(x) - len(x.lstrip()) for x in filled)
        laid = lay_block(texts, rust)
        for k, (n, text) in enumerate(full):
            for line in sorted(before.pop(n, []), key=lambda l: (l["kind"] != "code", l.get("line", 0))):
                rows += [r[:3] + (n, line.get("line")) for r in old_rows(line, rust, base)]
            mine = [r for r in laid if r[0] == k]
            hit = new_lines.get(n)
            cls = PLAIN if hit is None else ADD if hit["side"] == "new" else MOVED if member["s"] == "added" else PLAIN
            moved += cls == MOVED
            ranges = cut_ranges(hit) if hit is not None and hit["text"].strip() == text.strip() else []
            for (_, ind, _), body in zip(mine, paint(mine, text.strip(), ranges, "ins", line_links(path, n, text))):
                rows.append((cls, ind, body, n))
            for line in after.pop(n, []):
                rows += [r[:3] + (n, line.get("line")) for r in old_rows(line, rust, base)]
        for line in [x for part in (*before.values(), *after.values(), pending) for x in part]:
            rows += [r[:3] + (full[-1][0], line.get("line")) for r in old_rows(line, rust, base)]
    else:
        block = []

        def flush():
            laid = lay_block([l["text"] for l in block], rust)
            for k, l in enumerate(block):
                mine = [r for r in laid if r[0] == k]
                cls = ADD if l["side"] == "new" else DEL if l["side"] == "old" else PLAIN
                links = line_links(path, l["line"], l["text"]) if l["side"] != "old" else []
                for (_, ind, _), body in zip(mine, paint(mine, l["text"].strip(), cut_ranges(l), "ins" if l["side"] == "new" else "del", links)):
                    rows.append((cls, ind, body, l["line"] if l["side"] != "old" else 0, l["line"] if l["side"] == "old" else None))
            block.clear()

        for line in flat_rows:
            if line["kind"] == "code":
                block.append(line)
            else:
                flush()
                rows.append((NOTE, 0, html.escape(clean(line["text"])), 0))
        flush()
    member["d"] = [added, len(old_seen), 0, 0]
    if member["c"] and not any(r[0] in (ADD, DEL) for r in rows):
        sys.exit(f"no visible change in {member['n']} of {path}: {member['c']} lines")
    shown_total += member["c"]
    member["rows"] = rows
    nodes[member["o"]]["c"] += member["c"]
    nodes[member["o"]]["st"] |= member["st"]
    files[nodes[member["o"]]["f"]]["c"] += member["c"]

TAGS = re.compile(r"<[^>]+>")


def text_of(row):
    return html.unescape(TAGS.sub("", row[2]))


def signs_of(rows, new, old, path, without=""):
    """For each row, the marks as [character, length, sign]: the signs that the flow view shows in place of the syntax."""
    out, seen, home = [], collections.Counter(), {}
    for n, r in enumerate(rows):
        line = (r[4] if len(r) > 4 else None) if r[0] == DEL else r[3]
        side = "old" if r[0] == DEL else "new"
        found, mine = old if side == "old" else new, []
        out.append(mine)
        if r[0] in (NOTE, 5) or not line or found is None:
            continue
        text = text_of(r)
        solid = [k for k, ch in enumerate(text) if ch > " "]
        first = seen[side, line]
        seen[side, line] += len(solid)
        place = line << 16 | first
        home.setdefault((side, line), []).append((first, n, solid))
        if solid and any(a < place < b for a, b in found[1].get(line, [])):
            mine.append([0, 0, "j"])
        for at, length, sign, *more in found[0].get(line, []):
            if first <= at < first + len(solid) and sign not in without:
                mine.append([solid[at - first], length, sign, *more])
    for side, found in (("new", new), ("old", old)):
        if found and home:
            formats_in(rows, out, home, side, found[2])
    if home and "t" not in without:
        hide_types(rows, out, home, {"new": new, "old": old}, path)
    return out


def changed_places(row):
    """The characters of a row that are in a changed range."""
    out, at = set(), 0
    for piece in re.split(r"(<ins>.*?</ins>|<del>.*?</del>)", row[2]):
        size = len(html.unescape(TAGS.sub("", piece)))
        if piece.startswith(("<ins>", "<del>")):
            out.update(range(at, at + size))
        at += size
    return out


def hide_types(rows, out, home, sides, path):
    """Hide the explicit type of a variable when a tap on its name shows the type, and the type has no change."""
    def spot(side, place):
        for first, n, solid in home.get((side, place >> 16), []):
            if first <= (place & 65535) < first + len(solid):
                return n, solid[(place & 65535) - first]
        return None
    found = []
    for side, data in sides.items():
        lines = {line for s, line in home if s == side}
        for names, pattern, kind, start, end, equal in data[3] if data else []:
            a, b = (spot(side, start), spot(side, end - 1)) if start >> 16 in lines and end >> 16 in lines else (None, None)
            if a and b:
                found.append((side, names, pattern, kind, a, b, equal and spot(side, equal)))
    texts = {side: collections.defaultdict(set) for side in sides}
    for side, _, pattern, kind, *_ in found:
        texts[side][pattern].add(kind)
    for side, names, pattern, kind, (n1, c1), (n2, c2), equal in found:
        other = texts["old" if side == "new" else "new"].get(pattern)
        if side == "old" and other != {kind} or other and rows[n1][0] == ADD and other != {kind}:
            continue   # a changed type, or a deleted type with no name to tap
        if side == "new" and not all(TYPED.search(signatures.get((path, symbol), "")) for symbol in [local_at(path, *x) for x in names] or [""]):
            continue
        if len({rows[k][0] for k in range(n1, n2 + 1)}) > 1 or any(changed_places(rows[k]) & set(range(c1 if k == n1 else 0, c2 + 1 if k == n2 else 999)) for k in range(n1, n2 + 1)):
            continue
        for k in range(n1, n2 + 1):
            x, y = c1 if k == n1 else 0, c2 + 1 if k == n2 else len(text_of(rows[k]))
            out[k].append([x, y - x, "t"])
            if k > n1:
                out[k].append([0, 0, "j"])
        if equal:   # the value comes to the row of the name
            if equal[0] > n2:
                out[equal[0]].append([0, 0, "j"])
            after = equal[0] + 1
            if after < len(rows) and rows[after][0] == rows[n1][0] and not text_of(rows[equal[0]])[equal[1] + 1:].strip():
                out[after].append([0, 0, "j"])


TYPED = re.compile(r":(?!.*\{unknown\}).*\w")


def local_at(path, line, column):
    return next((symbol for first, _, symbol, definition in own_names.get((path, line), []) if first == column and definition and symbol.startswith("local ")), None)


def formats_in(rows, out, home, side, found):
    """Move each argument of a format string to its place in the string, when all the rows of the call have the same colour."""
    def spot(place):
        for first, n, solid in home.get((side, place >> 16), []):
            if first <= (place & 65535) < first + len(solid):
                return n, solid[(place & 65535) - first]
        return None
    lines = {line for s, line in home if s == side}
    for name, number, places, _, record, start, end in found:
        if (name, number) not in format_at or start >> 16 not in lines or end >> 16 not in lines:
            continue
        begin, stop = spot(start), spot(end - 1)
        if begin is None or stop is None or len({rows[k][0] for k in range(begin[0], stop[0] + 1)}) > 1:
            continue
        if places and not record:
            continue
        if number == 0 and begin[1] == 0 and begin[0]:
            out[begin[0]].append([0, 0, "j"])   # the string goes on the row of its macro
        if not places:
            continue
        holes, sizes, arguments, (a, b) = record
        spots = [spot(h) for h in holes]
        ends_ = [(spot(x), spot(y - 1)) for x, y in arguments]
        first, last = spot(a), spot(b - 1)
        if None in spots or first is None or last is None or any(None in e for e in ends_):
            continue
        for (n, at), size, ((n1, c1), (n2, c2)) in zip(spots, sizes, ends_):
            pieces = [[n1, c1, c2 + 1]] if n1 == n2 else [[n1, c1, len(text_of(rows[n1]))], *[[k, 0, len(text_of(rows[k]))] for k in range(n1 + 1, n2)], [n2, 0, c2 + 1]]
            out[n].append([at, size, "f", pieces])
        for k in range(first[0], last[0] + 1):
            x = first[1] if k == first[0] else 0
            y = last[1] + 1 if k == last[0] else len(text_of(rows[k]))
            out[k].append([x, y - x, "g"])


# ---- moves: both ends of each block that goes to an other member --------------------------------
old_changed = {(l["file"], l["line"]) for s in statements for l in s["lines"] if l["kind"] == "code" and l["side"] == "old"}
new_changed = {(l["file"], l["line"]) for s in statements for l in s["lines"] if l["kind"] == "code" and l["side"] == "new"}
MOVED_LINE = re.compile(r"^moved from (\S+):(\d+) to (\S+):(\d+)$")
MOVE_NOTE = re.compile(r"moved to |moved from |changed on the way|kept inside")
found_moves = []
for s in statements:
    for line in s["lines"]:
        ends_ = None
        if line["kind"] == "place" and line.get("sites"):
            olds, news = [x for x in line["sites"] if x["old"]], [x for x in line["sites"] if not x["old"]]
            if len(olds) == 1 and len(news) == 1:
                ends_ = [(x["file"], x["first"], x["last"]) for x in (olds[0], news[0])]
        elif line["kind"] == "note" and MOVED_LINE.match(line["text"]):
            a, b, c, d = MOVED_LINE.match(line["text"]).groups()
            ends_ = [(a, int(b), int(b)), (c, int(d), int(d))]
        if ends_ is None:
            continue
        a, b = member_at(ends_[0][0], "old", ends_[0][1]), member_at(ends_[1][0], "new", ends_[1][1])
        if a == b or (a, b, *ends_) in found_moves:
            continue
        last = found_moves[-1] if found_moves else None
        if last and last[:2] == (a, b) and last[2][2] + 1 == ends_[0][1] and last[3][2] + 1 == ends_[1][1]:
            found_moves[-1] = (a, b, (last[2][0], last[2][1], ends_[0][2]), (last[3][0], last[3][1], ends_[1][2]))
        else:
            found_moves.append((a, b, *ends_))


def token_changes(before, after):
    """The changed character ranges of each line, for the old lines and for the new lines."""
    def words(lines):
        return [(k, m.start(), m.end(), m.group()) for k, x in enumerate(lines) for m in re.finditer(r"\w+|[^\w\s]", x)]
    a, b = words(before), words(after)
    out = [[[] for _ in before], [[] for _ in after]]
    for op, i1, i2, j1, j2 in difflib.SequenceMatcher(None, [x[3] for x in a], [x[3] for x in b], autojunk=False).get_opcodes():
        if op != "equal":
            for k, first, last, _ in a[i1:i2]:
                out[0][k].append([first, last])
            for k, first, last, _ in b[j1:j2]:
                out[1][k].append([first, last])
    return out


def move_side(root, place, ranges, which):
    path, first, last = place
    lines = (root / path).read_text().split("\n")[first - 1:last]
    laid, out = lay_block(lines, path.endswith(".rs")), []
    low = min((r[1] for r in laid if r[2]), default=0)
    for k, text in enumerate(lines):
        mine = [r for r in laid if r[0] == k]
        cut = len(text) - len(text.lstrip())
        links = line_links(path, first + k, text) if which == "new" else []
        changed_line = bool(ranges[k]) and (path, first + k) in (new_changed if which == "new" else old_changed)   # else it moved as it was
        cls = (ADD if which == "new" else DEL) if changed_line else MOVED
        body = paint(mine, text.strip(), [[a - cut, b - cut] for a, b in ranges[k]], "ins" if which == "new" else "del", links)
        out += [(cls, ind - low, html_text, first + k, first + k) for (_, ind, _), html_text in zip(mine, body)]
    found = parsed.get(path, (0, 0, None))[2] if which == "new" else parsed_old.get(path)
    signs = signs_of([(ADD, *r[1:]) for r in out], found, None, path, "rRx" if which == "new" else "rRxt")   # ADD: each side has the line numbers of its own tree
    return [[*r[:3], *([mine] if mine else [])] for r, mine in zip(out, signs)]


moves = []
for a, b, was, now in found_moves:
    changes_ = token_changes(*[(root / p).read_text().split("\n")[x - 1:y] for root, (p, x, y) in ((OLD, was), (SRC, now))])
    at = len(moves)
    moves.append({"f": [a, was[0], was[1], was[2], move_side(OLD, was, changes_[0], "old")],
                  "t": [b, now[0], now[1], now[2], move_side(SRC, now, changes_[1], "new")]})
    members[a]["d"][3] += was[2] - was[1] + 1
    members[b]["d"][2] += now[2] - now[1] + 1
    for m, here in ((a, "f"), (b, "t")):
        rows = members[m]["rows"]
        if rows is None:
            sys.exit(f"a move to or from {members[m]['n']}, which has no change")
        _, first, last = was if here == "f" else now
        def inside(r):
            return first <= ((r[4] if len(r) > 4 else None) or 0) <= last if here == "f" else (r[4] if len(r) > 4 else None) is None and first <= r[3] <= last
        hits = [k for k, r in enumerate(rows) if r[0] != NOTE and inside(r)]
        notes = [k for k, r in enumerate(rows) if r[0] == NOTE and MOVE_NOTE.search(r[2])]
        at_row = hits[0] if hits else notes[0] if notes else 0
        slot = rows[at_row][3]
        rows[at_row:at_row] = [(5, rows[at_row][1], str(at), slot)]
        gone = {k + (k >= at_row) for k in hits}
        members[m]["rows"] = [r for k, r in enumerate(rows) if k not in gone]
for m in {x for a, b, *_ in found_moves for x in (a, b)}:
    members[m]["rows"] = [r for r in members[m]["rows"] if not (r[0] == NOTE and MOVE_NOTE.search(r[2]))]
left = [(members[m]["n"], r[2]) for m in changes for r in members[m]["rows"] if r[0] == NOTE]
print("moves:", [(members[a]["n"], was, members[b]["n"], now) for a, b, was, now in found_moves], "; notes that stay:", left)

# ---- the text of the members that have no change --------------------------------------------
def plain_rows(member):
    full = whole_text(member)
    if full is None:
        return None
    path, laid = files[member["f"]]["p"], lay_block(indented(full))
    groups = collections.defaultdict(list)
    for r in laid:
        groups[r[0]].append(r)
    return [(PLAIN, ind, body, n) for k, (n, text) in enumerate(full)
            for (_, ind, _), body in zip(groups[k], paint(groups[k], text.strip(), [], "ins", line_links(path, n, text)))]

# ---- control flow boxes ----------------------------------------------------------------------


def spans_of(rows):
    """The place of each row: (first, last) as in flow.py. A deleted row, a note and a move have no place of their own."""
    out, seen = [], collections.Counter()
    for r in rows:
        size = 0 if r[0] in (DEL, NOTE, 5) else len("".join(text_of(r).split()))
        out.append((r[3] << 16 | seen[r[3]], r[3] << 16 | seen[r[3]] + size))
        seen[r[3]] += size
    return out


class Boxes:
    """Change the places of a flow to rows. A row that two boxes share becomes two pieces with their own numbers."""

    def __init__(self, rows):
        self.rows, self.spans, self.pieces, self.home = rows, spans_of(rows), [], collections.defaultdict(list)
        self.sized = sorted((a, b, k) for k, (a, b) in enumerate(self.spans) if a < b)
        self.done = {k: a for a, _, k in self.sized}   # each row goes to the boxes from its start to its end
        self.lost = 0

    def take(self, ranges):
        out = []
        for p, q in ranges:
            for k in range(max(0, bisect.bisect_left(self.sized, (p,)) - 1), len(self.sized)):
                a, b, row = self.sized[k]
                if a >= q:
                    break
                first, last = max(a, p, self.done[row]), min(b, q)
                if first >= last:
                    continue
                if first > self.done[row] and not CLOSER.match(self.part(row, self.done[row], first)):
                    self.lost += 1
                    first = self.done[row]
                self.done[row] = last
                piece = [row, first - a, last - a, b - a]
                if out or not CLOSER.match(self.part(row, first, last)):   # else the frame of the box above shows this bracket
                    out.append(piece)
                    self.home[row].append((out, piece))
        return out

    def part(self, row, first, last):
        a = self.spans[row][0]
        return "".join(text_of(self.rows[row]).split())[first - a:last - a]

    def flow(self, flow):
        out = []
        for box in flow:
            head = self.take(box[1])
            if box[0] == "b":
                out.append(["b", head, box[2]])
                continue
            more = self.more(box[4])
            out.append([box[0], head, self.lanes(box[2]), box[3], more])
        return out

    def lanes(self, lanes):
        out = []
        for label, head, flow, end, tail, more in lanes:
            taken = self.take(head)
            out.append([label, taken, self.more(more), self.flow(flow), int(end), self.take(tail)])
        return [[label, head, flow, end, tail, more] for label, head, more, flow, end, tail in out]

    def more(self, more):
        return [[self.lanes(chain), self.take(ranges)] for chain, ranges in more]

    def place_others(self, flow):
        """Put each row with no place of its own next to its line. Return the rows that no box has."""
        rest = []
        order = [k for k in range(len(self.rows)) if self.spans[k][0] == self.spans[k][1]]
        for k in order:
            if self.rows[k][0] not in (DEL, NOTE, 5):
                continue   # an empty line
            after = next((j for j in range(k + 1, len(self.rows)) if j in self.home or self.rows[j][3] != self.rows[k][3]), None)
            if after is not None and after in self.home and self.rows[after][3] == self.rows[k][3]:
                ranges, piece = self.home[after][0]
                ranges.insert(ranges.index(piece), [k, 0, 0, 0])
            else:
                before = next((j for j in range(k - 1, -1, -1) if j in self.home), None)
                if before is None:
                    rest.append(k)
                    continue
                ranges, piece = self.home[before][-1]
                ranges.insert(ranges.index(piece) + 1, [k, 0, 0, 0])
            self.home[k].append((ranges, [k, 0, 0, 0]))
        return rest + [row for a, b, row in self.sized if self.done[row] < b and not CLOSER.match(self.part(row, self.done[row], b))]

    def numbers(self, pieces):
        """The pairs (first row, last row) of a list of pieces."""
        out = []
        for row, first, last, size in pieces:
            if first or last < size:
                text = text_of(self.rows[row])
                solid = [k for k, ch in enumerate(text) if ch > " "]
                self.pieces.append([row, solid[first] if first else 0, solid[last - 1] + 1 if last < size else len(text)])
                row = len(self.rows) + len(self.pieces) - 1
            if out and out[-1] == row - 1:
                out[-1] = row
            else:
                out += [row, row]
        return out

    def numbered(self, flow):
        out = []
        for box in flow:
            if box[0] == "b":
                if box[1]:
                    out.append(["b", self.numbers(box[1]), box[2]])
                continue
            head = self.numbers(box[1])
            lanes, more = self.numbered_lanes(box[2]), self.numbered_more(box[4])
            if head or any(lane[1] or lane[2] for lane in lanes):   # else a move shows this code
                out.append([box[0], head, lanes, box[3], more] if more else [box[0], head, lanes, box[3]])
        return out

    def numbered_lanes(self, lanes):
        out = []
        for label, head, flow, end, tail, more in lanes:
            lane = [label, self.numbers(head), self.numbered(flow), end, self.numbers(tail), self.numbered_more(more)]
            while len(lane) > 4 and not lane[-1]:
                lane.pop()
            out.append(lane)
        return out

    def numbered_more(self, more):
        return [[self.numbered_lanes(chain), self.numbers(ranges)] for chain, ranges in more]


def add_flow(member, rows):
    """Add the signs and the boxes. Return (1 when it has boxes, the count of rows with no box)."""
    path = files[member["f"]]["p"]
    tree_file = parsed.get(path)
    if not rows or not path.endswith(".rs"):
        return 0, 0
    found = tree_file and member["k"] == "fn" and tree_file[0].get(member["nl"])
    member["signs"] = signs_of(rows, tree_file and tree_file[2], parsed_old.get(path), path, "" if found else "rRxycmt")   # with no boxes the words stay
    if not found:
        return 0, 0
    first, flow, inner = found
    maker = Boxes(rows)
    entry, made_flow = maker.take([[0, first]]), maker.flow(flow)
    rest = maker.place_others(made_flow)
    if rest:
        made_flow.append(["b", [[k, 0, 1, 1] for k in rest], 0])
    member["flow"] = [maker.numbers(entry), maker.numbered(made_flow), [k for k, r in enumerate(rows) if r[3] in inner], maker.pieces]
    return 1, len(rest) + maker.lost


made = lost_rows = 0
for member in members:
    if member["rows"]:
        a, b = add_flow(member, member["rows"])
        made, lost_rows = made + a, lost_rows + b

# ---- call edges ---------------------------------------------------------------------------
calls_total = 0
owner_line = collections.defaultdict(list)
for k, member in enumerate(members):
    if member["nl"]:
        owner_line[files[member["f"]]["p"]].append((member["l"], member["e"], k))
for (path, line), found in references.items():
    inside = [x for x in owner_line.get(path, []) if x[0] <= line <= x[1]]
    if not inside:
        continue
    m = max(inside)[2]
    for _, _, symbol in found:
        if symbol in part_id:
            parts[part_id[symbol]][3].add(m)
        target = defined.get(symbol)
        if target is None:
            continue
        kind = "calls" if members[target]["k"] == "fn" else "uses"
        calls_total += kind == "calls"
        if target not in members[m][kind]:
            members[m][kind].append(target)
texts, targets = {}, {}
for m, member in enumerate(members):
    path = files[member["f"]]["p"]
    if nodes[member["o"]]["k"] == "file":
        # the intent file names each changed file, so a name there is not a use
        texts[m] = (SRC / path).read_text() if (SRC / path).is_file() and not path.endswith(".intent") else ""
        targets[m] = path
    elif member["rows"] is not None:
        texts[m] = " ".join(TAGS.sub("", r[2]) for r in member["rows"])
for user, used in sorted(file_relations(texts, targets)):
    members[user]["uses"].append(used)
for m, member in enumerate(members):   # a call is new when only added lines hold it
    member["new"] = []
    if member["rows"]:
        old_text = " ".join(TAGS.sub("", r[2]) for r in member["rows"] if r[0] == DEL)
        for target in member["calls"]:
            name = members[target]["n"].rsplit(" > ", 1)[-1]
            hits = [r[0] for r in member["rows"] if f"data-go={target}>" in r[2]]
            if hits and all(h == ADD for h in hits) and not re.search(rf"\b{re.escape(name)}\b", old_text):
                member["new"].append(target)

def trait_of(header):
    """`Display` of `impl<T> Display for Name<T>`."""
    text, depth, at = re.sub(r"^(?:unsafe\s+|default\s+)*impl\s*", "", header), 0, 0
    if text.startswith("<"):
        for at, ch in enumerate(text):
            depth += (ch == "<") - (ch == ">" and text[at - 1] != "-")
            if not depth:
                break
        text = text[at + 1:]
    return text.split(" for ")[0].strip() if re.search(r"\bfor\b(?!\s*<)", text) else ""


# ---- write --------------------------------------------------------------------------------
hot = [k for k, n in enumerate(nodes) if n["c"]]
weight = collections.Counter()
for member in members:
    for target in member["calls"] + member["uses"]:
        a, b = member["o"], members[target]["o"]
        if a != b and nodes[a]["c"] and nodes[b]["c"]:
            weight[tuple(sorted((a, b)))] += 3 if target in member["new"] else 1
for member in members:   # the free items of a file stay with the types that have methods in the file
    home = file_mod.get(files[member["f"]]["p"])
    if home is not None and member["rows"] is not None and home != member["o"] and nodes[home]["c"]:
        weight[tuple(sorted((home, member["o"])))] += 1
weight = collections.Counter({k: 1 + min(w, 9) / 3 for k, w in weight.items()})
clusters = cluster(hot, weight, 9)
for one in [c for c in clusters if len(c) == 1]:   # an item alone goes to the group that it works with most
    pull = {k: sum(weight[tuple(sorted((one[0], x)))] for x in c) for k, c in enumerate(clusters) if c is not one}
    best = max(pull, key=pull.get)
    if pull[best]:
        clusters[best] = sorted(clusters[best] + one)
        clusters.remove(one)
for c in sorted(clusters, key=len, reverse=True):
    print("group", [nodes[k]["n"] for k in c])
VARIABLE = re.compile(r"<a v=(\d+)")


def with_links(text, targets):
    """Put the item of each project type behind its name: `&Place` is `&Place\\x01 number \\x02`."""
    return re.sub(r"\w+", lambda m: f"{m[0]}\x01{targets[m[0]]}\x02" if m[0] in targets else m[0], text) if targets else text


def types_of(member, rows):
    """The text with the type of each variable of a member, with the links to the types."""
    path, out = files[member["f"]]["p"], {}
    moved = [r for n in rows if n[0] == 5 and members[moves[int(n[2])]["t"][0]] is member for r in moves[int(n[2])]["t"][4]]
    for n in sorted({n for r in [*rows, *moved] if r[0] != 5 for n in VARIABLE.findall(r[2])}, key=int):
        head, colon, kind = signatures.get((path, f"local {n}"), "").partition(":")
        targets = {name: k for name, p, line, _ in type_defs.get(path, {}).get(f"local {n}", []) if (k := type_at(name, p, line)) is not None}
        out[n] = head + colon + with_links(kind, targets)
    return out


def head_of(symbol, places):
    """The text of an item or a field. Its explicit types are names in the source: the index has their targets."""
    text, targets = signatures.get(symbol, ""), {}
    words = set(re.findall(r"\w+", text))
    for place in places:
        raw = None
        for first, last, used in references.get(place, []):
            if used in defined and members[defined[used]]["k"] != "fn":
                raw = raw or raw_line(*place)
                name = raw[first:last].decode(errors="ignore")
                if name in words:
                    targets.setdefault(name, defined[used])
    own = re.search(r"(\w+)\W*$", symbol)
    targets.pop(own and own[1], None)
    return with_links(text, targets)


raw_lines = {}


def raw_line(path, line):
    if path not in raw_lines:
        raw_lines[path] = (SRC / path).read_bytes().split(b"\n")
    return raw_lines[path][line - 1]


type_defs = json.loads((OUT / ".." / "typedefs.json").read_text())   # typedefs.py makes it


def type_at(name, path, line):
    """The item with the definition of a type. An item starts at its first attribute, so the line is in its range."""
    around = [x for x in named.get((path, name), []) if x[0] <= line <= x[1]]
    if not around:
        no_item[name, path, line] += 1
    return max(around)[2] if around else None


no_item = collections.Counter()


def short_rows(member, rows):
    signs = member.get("signs") or [[] for _ in rows]
    return [[*r[:3], *([mine] if mine else [])] for r, mine in zip(rows, signs)]


def write_unchanged(f):
    """Write the members of a file that have no change: this work is the same for each file, so it runs in many processes."""
    out, counts = {}, [0, 0]
    for m in in_file[f]:
        rows = plain_rows(members[m])
        if rows:
            a, b = add_flow(members[m], rows)
            counts = [counts[0] + a, counts[1] + b]
            out[m] = [short_rows(members[m], rows), members[m]["flow"], types_of(members[m], rows)]
    if out:
        (OUT / f"f{f}.json").write_text(json.dumps(out, separators=(",", ":"), ensure_ascii=False))
    return f if out else None, *counts


def file_rows(f):
    """The full text of a file as [class, indent, html]. A changed file has its deleted lines too."""
    path = files[f]["p"]
    new, old = [(root / path).read_text(errors="replace").removesuffix("\n").split("\n") if (root / path).is_file() else [] for root in (SRC, OLD)]
    unit, out = 4 if path.endswith((".rs", ".py")) else 2, []

    def put(cls, lines, first=None):
        for k, text in enumerate(lines):
            body = text.strip()
            links = links_at(path, first + k, text) if first is not None and rust else []
            out.append([cls, (len(text) - len(text.lstrip())) // unit, paint([(0, 0, body)], body, [], "ins", links)[0]])

    rust = path.endswith(".rs")
    if in_library(path) or new == old:
        put(PLAIN, new, 1)
        return out
    for tag, a, b, c, d in difflib.SequenceMatcher(None, old, new, autojunk=False).get_opcodes():
        if tag == "equal":
            put(PLAIN, new[c:d], c + 1)
        else:
            put(DEL, old[a:b])
            put(ADD, new[c:d], c + 1)
    return out


def write_source(f):
    (OUT / f"s{f}.json").write_text(json.dumps(file_rows(f), separators=(",", ":"), ensure_ascii=False))


in_file = collections.defaultdict(list)
for m, member in enumerate(members):
    if member["rows"] is None:
        in_file[member["f"]].append(m)
    else:
        member["types"] = types_of(member, member["rows"])
        member["rows"] = short_rows(member, member["rows"])
lazy = []
with ProcessPoolExecutor(6, mp_context=multiprocessing.get_context("fork")) as pool:
    for f, a, b in pool.map(write_unchanged, sorted(in_file, key=lambda f: -len(in_file[f])), chunksize=4):
        made, lost_rows = made + a, lost_rows + b
        lazy += [f] if f is not None else []
    list(pool.map(write_source, range(len(files)), chunksize=8))
steps = []
for n in sorted({s["intent_step"] for s in statements}):
    text = next(s["step_text"] for s in statements if s["intent_step"] == n and s.get("step_text"))
    steps.append({"n": n, "t": text, "m": [m for m, mem in enumerate(members) if n in mem["st"] and mem["rows"] is not None]})
index = {
    "title": sys.argv[7], "moves": moves, "groups": clusters, "cols": COLS, "steps": steps,
    "files": [{"p": library_path(f["p"]), "r": f["r"], "n": f["nodes"], "c": f["c"], **({"x": 1} if in_library(f["p"]) else {})} for f in files],
    "nodes": [{"f": n["f"], "k": n["k"], "n": n["n"], "m": n["m"], "c": n["c"], "st": sorted(n["st"])} for n in nodes],
    "members": [[m["o"], m["k"], m["n"], m["f"], m["nl"], m["d"], sorted(m["st"]), m["calls"], m["uses"], m["new"], m["rows"],
                 m["flow"] if m["rows"] is not None else None, m["s"], m.get("types"), trait_of(m["g"])] for m in members],
}
heads = {}
for symbol, target in defined.items():
    if target in heads:
        continue
    member = members[target]
    path, at = files[member["f"]]["p"], member["nl"]
    flow_ = parsed.get(path, ({},))[0].get(at) if at else None
    heads[target] = head_of(symbol, [(path, n) for n in range(at, (flow_[0] >> 16 if flow_ else min(at + 12, member["e"])) + 1)] if at and member["k"] == "fn" else [])
notes = {}   # the comment of a library name that has no comment in its own text: a method of an `impl` has the one of the trait
for symbol, text in library["docs"].items():
    text = re.sub(r"\[([^\]]+)\]\(https?:[^)]*\)", r"\1", text)
    target = defined.get(symbol)
    if target is not None and in_library(files[members[target]["f"]]["p"]):
        if not re.match(r"\s*(?:///|/\*\*)", whole_text(members[target])[0][1]):
            notes.setdefault(f"g{target}", text)
    elif symbol in part_id and parts[part_id[symbol]][5] is None or symbol in {x[0] for x in alone}:
        notes[f"f{part_id[symbol]}"] = text
(OUT / "names.json").write_text(json.dumps({"notes": notes, "heads": heads, "parts": [[p[0], head_of(p[4], [p[5]] if p[5] else []), p[2], sorted(p[3])] for p in parts]}, separators=(",", ":"), ensure_ascii=False))
print(f"names: {len(heads)} items, {len(parts)} parts, {(OUT / 'names.json').stat().st_size // 1024} KiB")
(OUT / "index.json").write_text(json.dumps(index, separators=(",", ":"), ensure_ascii=False))
print(f"{len(files)} files, {len(nodes)} nodes, {len(members)} members; {shown_total} changed lines, all with a visible row")
print("types with no item:", len(no_item), no_item.most_common(6))
print("impl blocks:", dict(merged))
print(f"flows: {made} functions; {lost_rows} rows had no box and went to the last box")
print(f"calls: {calls_total} references to a function of the project; {sum(len(m['calls']) for m in members)} edges; {sum(m in member['calls'] for m, member in enumerate(members))} recursive")
print(f"index {(OUT / 'index.json').stat().st_size // 1024} KiB; {len(lazy)} text files, {sum((OUT / f'f{f}.json').stat().st_size for f in lazy) // 1024} KiB")
