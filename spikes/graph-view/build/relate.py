"""Relations between files that have no symbols, and groups of items that are used together."""
import collections
import re


def file_relations(texts, targets):
    """Return (user, used) pairs. `texts` is {key: text} and `targets` is {key: path}.

    A text uses a file when it has the name of the file in quotes or in a path, or when it uses a
    global (`window.name = ...`) that the file defines.
    """
    pairs = set()
    names = {k: re.compile(r"""(?<![\w.-])""" + re.escape(p.rsplit("/", 1)[-1]) + r"""(?![\w-])""") for k, p in targets.items()}
    globals_ = {}
    for k in targets:
        for name in re.findall(r"window\.(\w+)\s*=(?!=)", texts.get(k, "")):
            globals_[name] = k
    for user, text in texts.items():
        for used, pattern in names.items():
            if used != user and pattern.search(text):
                pairs.add((user, used))
        for name, used in globals_.items():
            if used != user and re.search(rf"\bwindow\.{name}\b", text):
                pairs.add((user, used))
    return pairs


def groups(items, weight, limit):
    """Join the pair of groups that has the best gain, until no join helps. A plain modularity search."""
    total = sum(weight.values()) or 1
    degree = collections.Counter()
    for (a, b), w in weight.items():
        degree[a] += w
        degree[b] += w
    where = {i: {i} for i in items}
    while True:
        best = None
        parts = {id(g): g for g in where.values()}
        between = collections.Counter()
        for (a, b), w in weight.items():
            ga, gb = id(where[a]), id(where[b])
            if ga != gb:
                between[tuple(sorted((ga, gb)))] += w
        for (ga, gb), w in between.items():
            a, b = parts[ga], parts[gb]
            if len(a) + len(b) > limit:
                continue
            gain = w / total - sum(degree[i] for i in a) * sum(degree[i] for i in b) / (2 * total * total)
            key = (gain, w, -min(a | b))
            if gain > 0 and (best is None or key > best[0]):
                best = (key, a, b)
        if best is None:
            return [sorted(g) for g in {id(g): g for g in where.values()}.values()]
        joined = best[1] | best[2]
        for i in joined:
            where[i] = joined
