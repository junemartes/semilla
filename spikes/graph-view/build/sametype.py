"""Which calls only borrow, copy or convert a value? The answer comes from the types that rust-analyzer gives.

A type and the type that the compiler coerces it to (`String` to `str`, `Vec<T>` to `[T]`) are two forms of the same data."""
import collections
import re

OWNERSHIP = {"clone", "cloned", "copied", "owned", "ref", "deref", "borrow", "into", "mut"}   # the words of the language for who owns a value
LIFE = re.compile(r"'\w+(?: \+ )?\s?|\bGlobal\b|\bRandomState\b")


def parts(text):
    """The parts of `a, b<c, d>` at its commas."""
    out, depth, last = [], 0, 0
    for k, ch in enumerate(text):
        if ch in "<([{":
            depth += 1
        elif ch in ")]}" or ch == ">" and text[k - 1] != "-":
            depth -= 1
        elif ch == "," and not depth:
            out.append(text[last:k])
            last = k + 1
    return [x.strip() for x in [*out, text[last:]] if x.strip()]


def head(kind):
    """(name, arguments) of `Name<A, B>`, or (None, [])."""
    m = re.fullmatch(r"([A-Za-z_][\w:]*)(?:<(.*)>)?", kind, re.S)
    return (m[1], parts(m[2]) if m[2] else []) if m else (None, [])


def clean(kind):
    """The type with no reference, lifetime and allocator."""
    kind = re.sub(r"&mut |&", "", LIFE.sub("", " ".join(kind.split())))
    before = None
    while before != kind:
        before, kind = kind, re.sub(r",\s*(?=[>,)\]])|(?<=[<(])\s*,\s*|<\s*>", "", kind)
    return kind.strip()


class Types:
    def __init__(self, answers):
        """`answers` has the text of each expression: {path: [[start, end, text], ...]}."""
        self.forms, seen = {}, collections.defaultdict(collections.Counter)
        for found in answers.values():
            for _, _, text in found:
                kind, to, _ = self.read(text)
                if to and clean(to) != clean(kind):
                    name, inside = head(clean(kind))
                    form = clean(to)
                    if name and not name.startswith(("dyn", "impl", "fn")):
                        for k, x in enumerate(inside):
                            form = re.sub(r"(?<![\w$])" + re.escape(x) + r"(?!\w)", f"${k}", form)
                        if "$" in form or not inside:
                            seen[name, len(inside)][form] += 1
        for key, forms in seen.items():
            form, count = forms.most_common(1)[0]
            if count > 1 and count * 2 > sum(forms.values()) and "dyn" not in form and not (key[1] == 0 and not re.fullmatch(r"\w+", form)):
                self.forms[key] = form

    @staticmethod
    def read(text):
        """(type, the type it is coerced to, the type of its items when it is an iterator)."""
        kind = re.search(r"Type:\s+(.*)", text) or re.search(r"```rust\n(.*?)\n```", text, re.S)
        to, item = re.search(r"Coerced to:\s+(.*)", text), re.search(r"Iterator<Item = (.*?)>`", text, re.S)
        return kind[1] if kind else "", to[1] if to else None, item[1] if item else None

    def plain(self, kind):
        """One form for all types with the same data."""
        return self.reduce(clean(kind))

    def reduce(self, kind):
        kind = kind.strip()
        if kind[:1] in "([" and kind[-1:] in ")]":
            inside = parts(kind[1:-1])
            if kind[0] == "[":
                return "[" + self.reduce(re.split(r";\s*[\w:{}]+$", kind[1:-1])[0]) + "]"
            return "(" + ", ".join(self.reduce(x) for x in inside) + ")"
        name, inside = head(kind)
        if not name:
            return kind
        inside = [self.reduce(x) for x in inside]
        form = self.forms.get((name, len(inside)))
        if form:
            return self.reduce(re.sub(r"\$(\d)", lambda m: inside[int(m[1])], form)) if form != kind else kind
        return name + (f"<{', '.join(inside)}>" if inside else "")

    def name(self, text):
        """The name of the type of an expression: `BTreeSet` for `BTreeSet<String>`."""
        kind = clean(self.read(text)[0])
        name, inside = head(kind)
        if name in ("Result", "Option") and inside:   # the list that a `Result` holds
            return f"{name} of {head(inside[0])[0] or 'list'}"
        return name

    def quiet(self, name, before, after):
        """True when the call `name()` gives the same value: the type before the call and after it."""
        if "{unknown}" in before + after:
            return False
        (a, _, item_a), (b, _, item_b) = self.read(before), self.read(after)
        a, b = self.plain(a), self.plain(b)
        one, two = item_a and self.plain(item_a), item_b and self.plain(item_b)
        if two and not one and set(name.split("_")) & {"iter", *OWNERSHIP}:   # `list.iter()`: all the items of the list, one after the other
            inside = [a[1:-1]] if a[:1] == "[" else head(a)[1]
            return bool(inside) and two == (inside[0] if len(inside) == 1 else f"({', '.join(inside)})")
        if one and not two:   # `.collect()` into a list: the same items
            return b == f"[{one}]"
        words = [w for w in name.split("_") if w not in ("as", "to")] or [name]
        rest = "".join(w for w in words if w != "into" or len(words) == 1)
        result = self.read(after)[0]
        owner = head(clean(result))[0] or "slice" if not clean(result).startswith("[") else "slice"
        if one:   # an adapter such as `rev` keeps the type of the items, but not their order
            return one == two and rest in OWNERSHIP
        return a == b and (rest in OWNERSHIP or rest == owner.lower())
