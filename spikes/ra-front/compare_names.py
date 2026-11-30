"""Compares the names of rust-analyzer (the output of `ra-front names`) with the name records
of rustc (the part `names` of each unit record of one tree in the cache of Semilla).

Usage: python3 -I compare_names.py RA_OUTPUT RECORD_FOLDER FILE...

A name is the byte range of one name token. Each def path is compared after two steps:
the generic arguments (`::<T>`) and the impl segments (`{impl#0}`) go away.
"""

import json
import pathlib
import re
import sys


def normal(path):
    """The def path with no generic arguments and no impl segments. The path `<X as T>::m`
    of an item of a trait impl becomes `X::m`."""
    path = re.sub(r"^<(.+?) as .+>::([^:]+)$", r"\1::\2", path)
    while True:
        cut = re.sub(r"::<[^<>]*>|<[^<>]*>", "", path)
        if cut == path:
            break
        path = cut
    return "::".join(part for part in path.split("::") if part and not part.startswith("{"))


def rustc_names(folder, files):
    """The defs of each name range of the files, over each unit record of the folder."""
    out = {}
    for record in sorted(pathlib.Path(folder).glob("*.jsonl")):
        with open(record) as handle:
            unit = json.loads(handle.readline()).get("unit", {})
        names = unit.get("names") or {}
        file_list = names.get("f", [])
        for definition in names.get("d", []):
            place = definition.get("i")
            if place and file_list[place[0]] in files:
                out.setdefault((file_list[place[0]], place[1], place[2]), set()).add(definition["p"])
        for file_index, start, end, def_index in names.get("p", []):
            name = file_list[file_index]
            if name not in files:
                continue
            target = "local" if def_index < 0 else names["d"][def_index]["p"]
            out.setdefault((name, start, end), set()).add(target)
    return out


def ra_names(path):
    """The def of each name range in the output of `ra-front names`."""
    out = {}
    with open(path) as handle:
        for line in handle:
            name, start, end, text, target = line.rstrip("\n").split("\t")
            out[(name, int(start), int(end))] = (text, target)
    return out


def difference_class(target, targets):
    """The class of one difference between the two definitions."""
    if target == "-":
        return "not resolved: " + ("a local" if "local" in targets else "an item")
    ra_parts = normal(target).split("::")
    for other in targets:
        parts = normal(other).split("::")
        if parts[-1] == ra_parts[-1] and set(ra_parts) <= set(parts) and len(parts) > len(ra_parts):
            return "the same item; the printed path of rust-analyzer has no function of an item in a body"
        if parts[-1] == ra_parts[-1] and other != "local" and target != "local":
            return "a trait item (rustc) and the item of an impl (rust-analyzer)"
    return "other"


def classes(different):
    out = {}
    for kind, key, text, target, targets in different:
        name = difference_class(target, targets)
        out[name] = out.get(name, 0) + 1
    return out


def extra_classes(extra):
    out = {}
    for key, (text, target) in extra:
        if target.startswith("?"):
            name = "a built-in type or attribute (no crate)"
        elif "::macros" in target or target.endswith("!"):
            name = "a macro"
        elif target == "local":
            name = "a local"
        else:
            name = "an item"
        out[name] = out.get(name, 0) + 1
    return out


def main():
    ra = ra_names(sys.argv[1])
    rustc = rustc_names(sys.argv[2], set(sys.argv[3:]))
    counts = {"equal": 0, "different": 0, "not resolved by rust-analyzer": 0, "not in the rustc record": 0}
    different = []
    for key, targets in sorted(rustc.items()):
        text, target = ra.get(key, ("", "-"))
        if target == "-":
            counts["not resolved by rust-analyzer"] += 1
            different.append(("not resolved", key, text, "-", sorted(targets)))
        elif normal(target) in {normal(t) for t in targets}:
            counts["equal"] += 1
        else:
            counts["different"] += 1
            different.append(("different", key, text, target, sorted(targets)))
    extra = [(key, value) for key, value in sorted(ra.items()) if key not in rustc and value[1] != "-"]
    counts["not in the rustc record"] = len(extra)
    print(json.dumps(counts))
    print(json.dumps({"classes of the differences": classes(different), "classes of the extra names": extra_classes(extra)}))
    for kind, key, text, target, targets in different:
        print(f"{kind}: {key[0]}:{key[1]}-{key[2]} `{text}`: rust-analyzer {target} | rustc {', '.join(targets)}")
    for key, (text, target) in extra:
        print(f"extra: {key[0]}:{key[1]}-{key[2]} `{text}`: rust-analyzer {target}")


main()
