"""Lay out one line of Rust for a narrow screen. The pass changes only white space.

A line that fits stays as it is. A longer line breaks at the best syntax boundary:
1. after an opening bracket that has no closing bracket on the line,
2. before a binary operator (`&&`, `||`, `|`),
3. after `=` when the right side then fits,
4. before the calls of a method chain,
5. inside the largest bracket group, where the items fill each line.
A token that is longer than the screen stays whole. The page wraps it.
"""
import re

TOKEN = re.compile(r'''
  (?P<ws>\s+)
 |(?P<comment>//[^\n]*)
 |(?P<raw>r\#+"(?:.|\n)*?"\#+)
 |(?P<str>b?"(?:\\.|[^"\\])*")
 |(?P<life>'[A-Za-z_][A-Za-z0-9_]*(?!'))
 |(?P<chr>'(?:\\.|[^'\\])')
 |(?P<vis>pub\((?:crate|super|self|in\ [\w:]+)\))
 |(?P<id>[A-Za-z_][A-Za-z0-9_]*(?:!(?=[(\[{]))?|\d\w*)
 |(?P<op>::|->|=>|&&|\|\||==|!=|<=|>=|\.\.=|\.\.|[-+*/%^&|]=|.)
''', re.X)
OPEN = {"(": ")", "[": "]", "{": "}"}
CLOSE = set(OPEN.values())
BEFORE_CLOSURE = {"(", "[", "{", ",", "=", "=>", "&&", "||", "move", "return", ":"}


class Tok:
    def __init__(self, text, sp):
        self.text, self.sp = text, sp


class Group:
    def __init__(self, open_text, sp):
        self.open, self.sp, self.items, self.close, self.close_sp = open_text, sp, [], "", False


def lex(line):
    out, sp = [], False
    for m in TOKEN.finditer(line):
        if m.lastgroup == "ws":
            sp = True
            continue
        out.append(Tok(m.group(), sp))
        sp = False
    return out


def tree(tokens):
    """Nest each matched bracket pair. A bracket with no partner stays a plain token."""
    stack = [[]]
    opened = []
    for t in tokens:
        if t.text in OPEN:
            g = Group(t.text, t.sp)
            stack[-1].append(g)
            stack.append(g.items)
            opened.append(g)
        elif t.text in CLOSE and opened and OPEN[opened[-1].open] == t.text:
            g = opened.pop()
            g.close, g.close_sp = t.text, t.sp
            stack.pop()
        else:
            stack[-1].append(t)
    while opened:
        g = opened.pop()
        stack.pop()
        parent = stack[-1]
        at = parent.index(g)
        parent[at:at + 1] = [Tok(g.open, g.sp)] + g.items
    return stack[0]


def flat(seq, lead=False):
    out = []
    for n, x in enumerate(seq):
        if x.sp and (n or lead):
            out.append(" ")
        if isinstance(x, Group):
            out.append(x.open + flat(x.items, True) + (" " if x.close_sp else "") + x.close)
        else:
            out.append(x.text)
    return "".join(out)


def is_tok(x, *texts):
    return isinstance(x, Tok) and x.text in texts


class Layout:
    def __init__(self, width, step=2):
        self.width, self.step = width, step

    def fits(self, ind, text):
        return self.step * ind + len(text) <= self.width

    def line(self, text, ind):
        """Lay out one source line at an indent level. Return (level, text) pairs."""
        if text.lstrip().startswith("//"):
            return [(ind, text.strip())]
        return self.lay(tree(lex(text.strip())), ind)

    def closure(self, seq):
        """The count of leading items that are the parameters of a closure, or 0."""
        at = 1 if seq and is_tok(seq[0], "move") else 0
        if at < len(seq) and is_tok(seq[at], "||"):
            return at + 1
        if at < len(seq) and is_tok(seq[at], "|"):
            end = next((k for k in range(at + 1, len(seq)) if is_tok(seq[k], "|")), None)
            return end + 1 if end else 0
        return 0

    def binary(self, seq):
        """The positions of the binary operators at depth zero."""
        out, inside = [], False
        for k, x in enumerate(seq):
            if is_tok(x, "&&"):
                out.append(k)
            elif is_tok(x, "||") and k and not is_tok(seq[k - 1], *BEFORE_CLOSURE):
                out.append(k)
            elif is_tok(x, "|"):
                if inside:
                    inside = False
                elif k == 0 or is_tok(seq[k - 1], *BEFORE_CLOSURE):
                    inside = True
                else:
                    out.append(k)
        return [k for k in out if k]

    def calls(self, seq):
        """The positions of each `.name(` at depth zero."""
        return [k for k in range(len(seq) - 2) if is_tok(seq[k], ".") and isinstance(seq[k + 1], Tok)
                and (isinstance(seq[k + 2], Group) or is_tok(seq[k + 2], "("))]

    def split(self, seq, cuts):
        edges = [0] + cuts + [len(seq)]
        return [seq[a:b] for a, b in zip(edges, edges[1:]) if a < b]

    def fill(self, parts, ind, cont, pre="", suf=""):
        """Put as many parts on each line as fit. The first line is at `ind`, the others at `cont`."""
        lines, cur, at, lead = [], [], ind, pre
        for n, part in enumerate(parts):
            end = suf if n == len(parts) - 1 else ""
            if self.fits(at, lead + flat(cur + part) + end):
                cur = cur + part
                continue
            if cur:
                lines.append((at, lead + flat(cur)))
                cur, at, lead = [], cont, ""
            if self.fits(at, lead + flat(part) + end):
                cur = part
                continue
            lines += self.lay(part, at, lead, end)
            at, lead = cont, ""
            if n == len(parts) - 1:
                return lines
        lines.append((at, lead + flat(cur) + suf))
        return lines

    def lay(self, seq, ind, pre="", suf=""):
        text = pre + flat(seq) + suf
        if not seq or self.fits(ind, text):
            return [(ind, text)]
        hanging = next((k for k, x in enumerate(seq[:-1]) if is_tok(x, *OPEN)), None)
        if hanging is not None and self.fits(ind, pre + flat(seq[:hanging + 1])):
            return [(ind, pre + flat(seq[:hanging + 1]))] + self.lay(seq[hanging + 1:], ind + 1, "", suf)
        cuts = self.binary(seq)
        if cuts:
            return self.fill(self.split(seq, cuts), ind, ind + 1, pre, suf)
        eq = next((k for k, x in enumerate(seq[:-1]) if is_tok(x, "=")), None)
        if eq is not None and self.fits(ind + 1, flat(seq[eq + 1:]) + suf) and self.fits(ind, pre + flat(seq[:eq + 1])):
            return [(ind, pre + flat(seq[:eq + 1])), (ind + 1, flat(seq[eq + 1:]) + suf)]
        calls = self.calls(seq)
        if len(calls) >= 2 and [k for k in calls if k]:
            return self.fill(self.split(seq, [k for k in calls if k]), ind, ind + 1, pre, suf)
        return self.group(seq, ind, pre, suf) or self.last_resort(seq, ind, pre, suf) or [(ind, text)]

    def last_resort(self, seq, ind, pre, suf):
        """Break after `=` or `=>`, after closure parameters, or before the one call of a chain."""
        eq = next((k for k, x in enumerate(seq[:-1]) if is_tok(x, "=", "=>")), None)
        if eq is not None and self.fits(ind, pre + flat(seq[:eq + 1])):
            return [(ind, pre + flat(seq[:eq + 1]))] + self.lay(seq[eq + 1:], ind + 1, "", suf)
        params = self.closure(seq)
        if params and params < len(seq) and self.fits(ind, pre + flat(seq[:params])):
            return [(ind, pre + flat(seq[:params]))] + self.lay(seq[params:], ind + 1, "", suf)
        call = next((k for k in self.calls(seq) if k), None)
        if call and self.fits(ind, pre + flat(seq[:call])):
            return [(ind, pre + flat(seq[:call]))] + self.lay(seq[call:], ind + 1, "", suf)
        return None

    def group(self, seq, ind, pre, suf):
        """Break inside the largest bracket group of the line."""
        groups = [k for k, x in enumerate(seq) if isinstance(x, Group) and x.items]
        if not groups:
            return None
        at = max(groups, key=lambda k: len(flat([seq[k]])))
        g = seq[at]
        head = pre + flat(seq[:at]) + (" " if g.sp and at else "") + g.open
        tail, close = seq[at + 1:], g.close
        inner = g.items
        while True:
            params = self.closure(inner)
            commas = [k + 1 for k, x in enumerate(inner) if is_tok(x, ",") and k + 1 < len(inner)]
            if params and not commas and self.fits(ind, head + flat(inner[:params])):
                rest = self.lay(inner[params:], ind + 1, "", close + flat(tail, True) + suf)
                return [(ind, head + flat(inner[:params]))] + rest
            last = inner[-1]
            if commas or params or not (isinstance(last, Group) and last.items) or len(inner) < 2:
                break
            if g.open == "{" or last.open == "{" or self.fits(ind + 1, flat(inner)):
                break
            head += flat(inner[:-1]) + (" " if last.sp else "") + last.open
            close = last.close + close
            inner = last.items
        if not self.fits(ind, head):
            return None
        parts = self.split(inner, commas)
        if head == pre + g.open and len(close) == 1 and g.open != "{":
            return self.fill(parts, ind, ind + 1, head, close + flat(tail, True) + suf)
        end = self.lay(tail, ind, close + (" " if tail[0].sp else ""), suf) if tail else [(ind, close + suf)]
        return [(ind, head)] + self.fill(parts, ind + 1, ind + 1) + end


def same_tokens(before, after):
    """True when the two texts differ only in white space."""
    return "".join(before.split()) == "".join("".join(t for _, t in after).split())
