"""Build the control flow boxes of each function from the syntax tree that Semilla prints.

A flow is a list of boxes. A range is [first place, last place), and a place is a line and a count of characters:
  ["b", ranges, exit]                      statements in a straight run
  ["if", ranges, lanes]                    a decision; a lane is [label, ranges of its head, flow, ends]
  ["match", ranges, lanes]
  ["loop", ranges, lanes]                  a loop with a keyword
  ["chain", ranges, lanes, exit]           a method chain; each lane is one call, with the ranges after its flow as a last
                                           part. Its label is "each" when the call runs for each item, "fn" for an other closure
The head of a decision or a loop can hold chains: its last part is then [[lanes of the chain, ranges after it], ...].
  ["fn", ranges, lanes]                    an other closure
  ["def", ranges, lanes]                   a closure that a `let` names, or an inner function
"""
import bisect
import json
import re
import subprocess

CONTROL = {"IF_EXPR", "MATCH_EXPR", "FOR_EXPR", "WHILE_EXPR", "LOOP_EXPR", "CLOSURE_EXPR", "LET_STMT", "FN"}
EXITS = {"RETURN_EXPR": "return", "BREAK_EXPR": "break", "CONTINUE_EXPR": "continue"}
CLOSER = re.compile(r"^(?:[\])};,\s]*|\}\s*else\s*\{)$")   # only closing brackets
CHAIN = {"METHOD_CALL_EXPR", "TRY_EXPR", "AWAIT_EXPR"}
COLS = 42
CAPTURE = re.compile(rb"(?<!\{)(?:\{\{)*\{([a-z_]\w*)[:}]")   # `{name}` or `{name:?}`, not `{{name}}`
PER_ITEM = re.compile(r"(?:/|\[)(?!Into|From)\w*Iterator(?:#|\])\w+\(\)\.$")   # the trait, or the own version of a type: `impl#[Iter][Iterator]any().`
LINE_NOTE = re.compile(rb"[,;]?[ \t]*//[^\n]*")
HOLE = re.compile(r"\\u\{[^}]*\}|\\[^u]|\{\{|\}\}|\{(\w*)(:[^{}]*)?\}")   # a place in a format string, and what only looks like one
WORDS = {"AMP2": "and", "PIPE2": "or", "EQ2": "is", "NEQ": "is not", "LTEQ": "≤", "GTEQ": "≥"}
PAIRS = {"&&": "and", "||": "or", "==": "is", "!=": "is not", "<=": "≤", ">=": "≥"}   # the same operators in the arguments of a macro
OPERANDS = {"IDENT", "R_PAREN", "R_BRACK", "R_CURLY", "QUESTION", "STRING", "CHAR", "BYTE", "BYTE_STRING"}
PRIMITIVES = {"bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64"}
PATHS = {"NAME_REF", "TYPE_ANCHOR", "PATH_SEGMENT", "PATH"}
PATH_TOKENS = {"IDENT", "COLON", "COLON2", "CRATE_KW", "SUPER_KW", "SELF_KW", "SELF_TYPE_KW"}
ONE_LINE = {"CALL_EXPR", "METHOD_CALL_EXPR", "PATH_EXPR", "PATH_TYPE", "BIN_EXPR", "PREFIX_EXPR", "TRY_EXPR", "REF_EXPR", "PAREN_EXPR", "TUPLE_EXPR", "MACRO_EXPR", "TUPLE_STRUCT_PAT", "LET_EXPR", "FIELD_EXPR", "INDEX_EXPR", "LET_STMT", "EXPR_STMT", "RETURN_EXPR", "ARRAY_EXPR", "CAST_EXPR", "RANGE_EXPR"}
NO_EFFECT = {"allow", "expect", "warn", "deny", "forbid", "must_use", "inline", "cold", "track_caller"}   # the Rust reference: attributes for diagnostics and for code generation
STOPS = ("panic", "unreachable", "todo", "unimplemented", "bail")


class Node:
    __slots__ = ("kind", "start", "end", "token", "kids", "a", "b", "up")


class File:
    def __init__(self, text, binary, each=frozenset(), modules=None, kinds=None, types=None, chooses=frozenset(), asks=frozenset()):
        self.asks = asks   # (line, column) of each call of a macro that is a `match` with the results true and false
        self.kinds, self.known, self.calm = kinds or {}, types, {}   # (start, end) of an expression -> its type
        self.chooses = chooses   # (line, column) of each call of a method that returns a type of its caller's choice
        self.modules = modules or {}   # (line, column) of a name -> True for a module, from the index
        self.each = each   # (line, column) of each call of a method of an iterator trait
        self.chains, self.marks, self.patterns, self.boxed = {}, {}, [], set()
        self.inputs = {}   # a closure of a call block -> ("each" or "with", True when its body is below the name of the call)
        self.raw = text.encode()
        self.starts = [0] + [k + 1 for k, ch in enumerate(self.raw) if ch == 10]
        entries = json.loads(subprocess.run([binary, "intent", "syntax"], input=self.raw, capture_output=True, check=True, timeout=120).stdout)
        self.nodes = []
        for e in entries:
            n = Node()
            n.kind, n.start, n.end, n.token, n.kids, n.up = e["kind"], e["start"], e["end"], e["token"], [], None
            n.a, n.b = self.line(n.start), self.line(max(n.start, n.end - 1))
            self.nodes.append(n)
            if e["parent"] is not None:
                n.up = self.nodes[e["parent"]]
                n.up.kids.append(n)
        self.functions = {}
        for n in self.nodes:
            if n.kind == "FN":
                name = next((k for k in n.kids if k.kind == "NAME"), None)
                if name:
                    self.functions[name.a] = n

    def place(self, n):
        """(line, column) of a node, in bytes."""
        return n.a, n.start - self.starts[n.a - 1]

    def bound(self, pattern, name):
        """The first place in a pattern that defines `name`: `A(x) | B(x)` is one variable."""
        found, stack = None, [pattern]
        while stack:
            n = stack.pop()
            if n.kind == "NAME" and n.up.kind == "IDENT_PAT" and self.text(n) == name:
                found = n if found is None or n.start < found.start else found
            stack += n.kids
        return found

    def variable(self, n, name):
        """The definition of the variable `name` for code at the node `n`: the nearest scope around it that has the name."""
        at = n
        while at.up:
            scope, places = at.up, []
            if scope.kind == "STMT_LIST":
                places = [child_like(k, "_PAT") for k in scope.kids if k.kind == "LET_STMT" and k.end <= at.start]
            elif scope.kind == "MATCH_ARM":
                places = [k for k in scope.kids if k.kind.endswith("_PAT") and k is not at]
            elif scope.kind == "FOR_EXPR" and at.kind == "BLOCK_EXPR":
                places = [child_like(scope, "_PAT")]
            elif scope.kind in ("CLOSURE_EXPR", "FN"):
                places = [child_like(k, "_PAT") for k in (child(scope, "PARAM_LIST") or scope).kids if k.kind == "PARAM"]
            elif scope.kind in ("IF_EXPR", "WHILE_EXPR") and at.kind == "BLOCK_EXPR" and at is child(scope, "BLOCK_EXPR"):
                places = self.conditions(next(k for k in scope.kids if not k.token))
            elif scope.kind == "BIN_EXPR" and at is not next(k for k in scope.kids if not k.token):
                places = self.conditions(next(k for k in scope.kids if not k.token))
            for pattern in reversed([p for p in places if p]):
                found = self.bound(pattern, name)
                if found:
                    return found
            if scope.kind == "FN":
                return None
            at = scope
        return None

    def conditions(self, n):
        """The patterns of `let a = b && let c = d`."""
        if n.kind == "LET_EXPR":
            return [child_like(n, "_PAT")]
        return [p for k in n.kids if not k.token for p in self.conditions(k)] if n.kind == "BIN_EXPR" else []

    def captures(self):
        """The variables that a format string names: (line, first column, last column, place of the definition)."""
        out = []
        for n in self.nodes:
            if not (n.token and n.kind == "STRING" and n.up.kind == "TOKEN_TREE"):
                continue
            for m in CAPTURE.finditer(self.raw, n.start, n.end):
                found = self.variable(n, m[1].decode())
                if found:
                    line = self.line(m.start(1))
                    out.append((line, m.start(1) - self.starts[line - 1], m.end(1) - self.starts[line - 1], self.place(found)))
        return out

    def line(self, offset):
        return bisect.bisect_right(self.starts, offset)

    def text(self, n):
        return self.raw[n.start:n.end].decode()

    # ---- flow: all places are byte offsets; `placed` changes them to (line, count of characters before) at the end ----
    def flow(self, line):
        """(the end of the head, the boxes, the lines of each `return` that leaves an inner function with no box)."""
        fn = self.functions.get(line)
        block = fn and child(fn, "BLOCK_EXPR")
        if not block or block.a == block.b:
            return None
        self.boxed = set()
        flow = self.block(block)
        return self.at(inside(block)[0]), self.placed(flow), self.inner_returns(fn)

    def at(self, offset):
        """A place as one number: the line, and the count of characters before it on the line that are not spaces."""
        line = self.line(offset)
        return line << 16 | len("".join(self.raw[self.starts[line - 1]:offset].decode(errors="ignore").split()))

    def placed(self, flow):
        def pairs(ranges):
            return [[self.at(a), self.at(b)] for a, b in ranges]
        def lanes(found):
            return [[lane[0], pairs(lane[1]), self.placed(lane[2]), lane[3], pairs(lane[4]) if len(lane) > 4 else [], more(lane[5]) if len(lane) > 5 else []] for lane in found]

        def more(found):
            return [[lanes(chain), pairs(ranges)] for chain, ranges in found]
        return [[box[0], pairs(box[1]), *box[2:]] if box[0] == "b" else
                [box[0], pairs(box[1]), lanes(box[2]), box[3] if len(box) > 3 else 0, more(box[4]) if len(box) > 4 else []]
                for box in flow]

    def rest(self, a, b):
        """True when the text from a to b has more than closing brackets."""
        return not re.fullmatch(rb"[\])};,\s]*", self.raw[a:b])

    def inner_returns(self, fn):
        """The lines of each `return` that leaves an inner function or a closure with no box, not `fn`."""
        lines, stack = [], [(k, False) for k in fn.kids]
        while stack:
            n, inner = stack.pop()
            if n.kind == "RETURN_EXPR":
                if inner:
                    lines.append(n.a)
                else:
                    self.mark(child(n, "RETURN_KW"), "r" if any(not k.token for k in n.kids) else "R")
            if n.kind in ("FN", "CLOSURE_EXPR"):
                inner = id(n) not in self.boxed
            elif n.kind == "BLOCK_EXPR" and any(k.token and self.text(k) == "async" for k in n.kids):
                inner = True
            stack += [(k, inner) for k in n.kids]
        return lines

    def block(self, block):
        """The flow of a block without its braces."""
        return self.run([k for k in (child(block, "STMT_LIST") or block).kids if not k.token], *inside(block))

    def run(self, statements, first, last):
        flow, at = [], first
        for s in statements:
            for control in self.controls(s):
                if control.start < at:
                    continue
                made = self.box(control, at)   # with the comments above the statement
                if made is None:
                    continue
                flow.append(made)
                at = control.end
            if at < s.end and (at <= s.start or self.rest(at, s.end)):
                if at > s.start and self.raw[at - 1:at] == b"}" and not flow[-1][0] == "chain":
                    at -= 1   # `})?` shows its brackets, so the `?` stays at its call
                self.plain(flow, at, s.end)
                self.leaves(flow[-1], s)
            elif flow and flow[-1][0] == "chain" and self.exit_of(s):
                flow[-1][3] = 1
            at = self.line_note(s.end, last)
            self.plain(flow, s.end, at)
        self.plain(flow, at, last)
        return flow

    def line_note(self, at, last):
        """The end of a comment on the same line after `at`, or `at`."""
        found = LINE_NOTE.match(self.raw, at, last)
        return found.end() if found else at

    def plain(self, flow, a, b):
        if a >= b or not self.raw[a:b].strip():
            return
        if flow and flow[-1][0] == "b" and not flow[-1][2]:
            flow[-1][1][-1][1] = b
        else:
            flow.append(["b", [[a, b]], 0])

    def exit_of(self, s):
        inner = s.kids[0] if s.kind == "EXPR_STMT" and s.kids else s
        if inner.kind in EXITS:
            return EXITS[inner.kind]
        call = inner if inner.kind == "MACRO_CALL" else child(inner, "MACRO_CALL") if inner.kind == "MACRO_EXPR" else None
        return "stop" if call and self.text(call).split("!")[0].split("::")[-1] in STOPS else 0

    def leaves(self, box, s):
        """Mark a box that leaves the function or the loop at its last statement."""
        box[2] = self.exit_of(s) or box[2]

    def controls(self, s):
        """The outermost control expressions of a statement that need a box."""
        found, stack = [], [s]
        while stack:
            n = stack.pop()
            if n.token:
                continue
            if n.kind in CHAIN and self.wants_chain(n, s):
                found.append(n)
                continue
            if n.a == n.b and not (n.kind == "LET_STMT" and (self.named_closure(n) or child(n, "LET_ELSE"))) and self.short(n):
                continue
            if n.kind in CONTROL and (n.kind != "FN" or n is s) and self.usable(n):
                found.append(n)
                continue
            if n.kind == "FN":
                continue
            stack += reversed(n.kids)
        return sorted(found, key=lambda n: n.start)

    def short(self, n):
        """True when the source line of the node fits on one row of the phone."""
        return len(self.raw[self.starts[n.a - 1]:self.starts[n.a] if n.a < len(self.starts) else None].decode().strip()) <= COLS

    def named_closure(self, n):
        """The closure of `let name = |args| body`."""
        closure = child(n, "CLOSURE_EXPR")
        return closure if closure and child(n, "IDENT_PAT") else None

    def body_of(self, closure):
        return [k for k in closure.kids if not k.token and k.kind not in ("PARAM_LIST", "RET_TYPE")][-1]

    # ---- method chains ----
    def chain(self, n):
        """The calls of a method chain from the first to the last, with the call where the blocks start."""
        if id(n) in self.chains:
            return self.chains[id(n)]
        calls, at = [], n
        while at.kind in CHAIN:
            if at.kind == "METHOD_CALL_EXPR" and not self.quiet(at):
                calls.append(at)
            at = next(k for k in at.kids if not k.token)
        calls.reverse()
        each = [self.runs_for_each_item(c) for c in calls]
        content = [self.content(c) for c in calls]
        busy = [k for k, c in enumerate(calls) if content[k] and content[k][2] and content[k][3]]   # `a.extend(xs.iter()…)` is not a chain: only its argument is
        works = [k for k, c in enumerate(calls) if each[k] and args_of(c) or closure_of(c)]
        found = None
        if (busy or works) and not self.controls(at):
            first = min(busy + works)
            if works and works[0] == first:   # the iterator starts before its first closure: `iter()`, `copied()`
                while first and each[first - 1]:
                    first -= 1
                if first and each[works[0]] and not args_of(calls[first - 1]):
                    first -= 1
            if not self.controls_before(calls[:first]):
                found = {"calls": calls[first:], "each": each[first:], "content": content[first:], "busy": bool(busy)}
        self.chains[id(n)] = found
        return found

    def controls_before(self, calls):
        """A box in the arguments of a call above the blocks: the statement then shows that box and not the chain."""
        return any(self.content(c) for c in calls)

    def wants_chain(self, n, s):
        """A chain gets blocks when one of its closures has a flow, or when it is the value of the statement and is long."""
        found = self.chain(n)
        return bool(found) and (found["busy"] or not self.rest(n.end, s.end) and n.end - n.start > 26 and (n.a < n.b or not self.short(n)))

    def runs_for_each_item(self, call):
        """True for a method of an iterator trait: it runs its closure one time for each item."""
        return self.place(child(call, "NAME_REF")) in self.each

    def content(self, call):
        """The part of a call with rows of its own: ("block", its block), or ("run", the nodes), then the closure, and True when it has a flow."""
        arguments, closure = args_of(call), closure_of(call)
        if closure:
            body = self.body_of(closure)
            if open_block(body):
                return "block", [body], closure, True
            if body.kind == "BLOCK_EXPR":
                return None
            busy = bool(self.controls(body))
            return ("run", [body], closure, busy) if busy or body.a < body.b or body.end - child(call, "DOT").start > COLS else None
        found = [c for k in arguments for c in self.controls(k)]
        return ("run", arguments, None, True) if any(c.a < c.b for c in found) else None

    def chain_box(self, n, start):
        found = self.chain(n)
        calls, each, content, lanes = found["calls"], found["each"], found["content"], []
        dots = [child(c, "DOT").start for c in calls] + [n.end]
        for k, call in enumerate(calls):
            self.call_marks(call)
            kind, lane = "each" if self.round(calls, each, k) else "fn" if content[k] and content[k][2] else "", None
            if closure_of(call):
                self.inputs[id(closure_of(call))] = ("each" if each[k] else "with", content[k] is not None)
            if content[k] is None:
                lanes.append([kind, [[dots[k], dots[k + 1]]], [], 0])
                continue
            how, nodes, closure, _ = content[k]
            if closure:
                self.boxed.add(id(closure))
            a, b = inside(nodes[0]) if how == "block" else (nodes[0].start, nodes[-1].end)
            flow = self.block(nodes[0]) if how == "block" else self.run(nodes, a, b)
            tail = [[b, dots[k + 1]]] if self.rest(b, dots[k + 1]) else []
            lanes.append([kind, [[dots[k], a]], flow, 0, tail])
        return ["chain", [[start, dots[0]]], lanes, 0]

    def round(self, calls, each, k):
        """True for a call that each item goes through: from the first call of the iterator to its last closure."""
        if not each[k]:
            return False
        a = b = k
        while a and each[a - 1]:
            a -= 1
        while b + 1 < len(calls) and each[b + 1]:
            b += 1
        works = [x for x in range(a, b + 1) if args_of(calls[x])]
        return any(args_of(calls[x])[-1].kind in ("CLOSURE_EXPR", "PATH_EXPR") for x in works) and k <= works[-1]

    def quiet(self, call):
        """True for a call such as `iter()` or `to_string()`: by its types, it only borrows, copies or converts the value."""
        if id(call) not in self.calm:
            before, after = self.kinds.get((call.kids[0].start, call.kids[0].end)), self.kinds.get((call.start, call.end))
            self.calm[id(call)] = bool(before and after) and not args_of(call) and not any(k.kind == "COMMENT" for k in call.kids) and self.known.quiet(self.text(child(call, "NAME_REF")), before, after)
        return self.calm[id(call)]

    def quiet_marks(self):
        """The code that says only who owns a value: the compiler checks it, and the flow does not need it."""
        def inner(n):
            while n and n.kind != "FN":
                n = n.up
            return bool(n)

        def raw_code(n):   # a pointer in `unsafe` code is not a reference
            while n:
                if n.kind == "FN" or n.kind == "BLOCK_EXPR":
                    if child(n, "UNSAFE_KW"):
                        return True
                n = n.up
            return False
        for n in self.nodes:
            if n.kind == "METHOD_CALL_EXPR" and self.quiet(n):
                tokens = [k for part in n.kids[1:] for k in self.nodes_in(part) if k.token and k.kind != "WHITESPACE"]
                for k in tokens:
                    self.marks[k.start] = (k.end, "u")
            elif n.kind in ("REF_EXPR", "REF_PAT") and child(n, "AMP") and not child(n, "RAW_KW") and not raw_code(n):
                self.marks[child(n, "AMP").start] = (child(n, "AMP").end, "u")
            elif n.kind in ("AMP", "STAR") and n.up.kind == "TOKEN_TREE" and self.prefix(n):
                self.marks[n.start] = (n.end, "u")
            elif n.kind == "PREFIX_EXPR" and child(n, "STAR") and not raw_code(n):
                self.marks[child(n, "STAR").start] = (child(n, "STAR").end, "u")
            elif n.kind == "USE" and inner(n) or n.kind == "ATTR" and child_like(n, "META") and self.text(child_like(n, "META")).split("(")[0].strip() in NO_EFFECT:
                self.quiet_tokens(n)   # a tap on a name shows its full path
            elif n.kind == "MACRO_EXPR" and self.is_text(n):
                call = child(n, "MACRO_CALL")
                tree = child(call, "TOKEN_TREE")
                for k in [*(k for part in call.kids if part is not tree for k in self.nodes_in(part) if k.token and k.kind != "WHITESPACE"), tree.kids[0], tree.kids[-1]]:
                    self.marks[k.start] = (k.end, "u")
            elif n.kind == "LET_ELSE" and n.a == n.b:
                a, b = inside(child(n, "BLOCK_EXPR"))
                for start, end in ((child(n, "ELSE_KW").start, child(n, "ELSE_KW").end), (a - 1, a), (b, b + 1)):
                    self.marks[start] = (end, "u")
            elif n.kind == "IF_EXPR" and n.a == n.b and n.up.kind != "IF_EXPR":   # `if a { b } else { c }` in one line
                node = n
                while node:
                    then, *other = [k for k in node.kids if k.kind == "BLOCK_EXPR"]
                    for block, word in ((then, "then"), *((x, None) for x in other)):
                        a, b = inside(block)
                        self.marks[a - 1] = (a, "w", word) if word else (a, "u")
                        self.marks[b] = (b + 1, "u")
                    node = child(node, "IF_EXPR") if child(node, "ELSE_KW") else None
        for n in self.nodes:   # `name: name.clone()` is `name`
            if n.kind == "RECORD_EXPR_FIELD" and child(n, "COLON"):
                name, value = child(n, "NAME_REF"), next(k for k in reversed(n.kids) if not k.token)
                shown = [k for k in self.nodes_in(value) if k.token and k.kind != "WHITESPACE" and self.marks.get(k.start, (0, ""))[1] != "u"]
                if name and len(shown) == 1 and shown[0].kind == "IDENT" and self.text(shown[0]) == self.text(name) and value is not name:
                    self.quiet_tokens(name)
                    self.marks[child(n, "COLON").start] = (child(n, "COLON").end, "u")

    def prefix(self, n):
        """True for `&x` or `*x` as an argument of a macro."""
        k = n.up.kids.index(n)
        before = next((x for x in reversed(n.up.kids[:k]) if x.kind not in ("WHITESPACE", "COMMENT")), None)
        after, up = n.up.kids[k + 1], n.up
        while up and up.kind not in ("MACRO_RULES", "MACRO_DEF"):
            up = up.up
        return not up and before is not None and before.kind in ("L_PAREN", "L_BRACK", "COMMA") and after.kind in ("IDENT", "SELF_KW", "L_PAREN", "L_BRACK", "STRING", "AMP", "STAR")

    def quiet_tokens(self, n):
        for k in self.nodes_in(n):
            if k.token and k.kind != "WHITESPACE" and k.kind != "COMMENT":
                self.marks[k.start] = (k.end, "u")

    def is_text(self, n):
        """True for a macro that only makes a text from its first argument: by its type, `format!("…")` is the text."""
        tree = child(child(n, "MACRO_CALL"), "TOKEN_TREE")
        first = tree and next((k for k in tree.kids[1:] if k.kind != "WHITESPACE"), None)
        kind = self.kinds.get((n.start, n.end))
        return bool(first) and first.kind == "STRING" and bool(kind) and self.known.plain(self.known.read(kind)[0]) == "str"

    def questions(self, solid, rank):
        """`matches!(x, A | B if c)` is `x is A or B and c`. Return the types before the names of its patterns."""
        out = []
        for n in self.nodes:
            if n.kind != "MACRO_CALL" or not child(n, "TOKEN_TREE"):
                continue
            path, tree = child(n, "PATH"), child(n, "TOKEN_TREE")
            name = next((k for k in reversed(list(self.nodes_in(path))) if k.kind == "NAME_REF"), None)
            comma = child(tree, "COMMA")
            if not name or self.place(name) not in self.asks or not comma:
                continue
            up = n.up.up
            negative = up and up.kind == "PREFIX_EXPR" and child(up, "BANG")
            if negative:
                self.marks[negative.start] = (negative.end, "u")
            self.quiet_tokens(path)
            last = [k for k in tree.kids[:-1] if k.kind != "WHITESPACE"][-1]
            for k in [child(n, "BANG"), tree.kids[0], tree.kids[-1], *([last] if last.kind == "COMMA" and last is not comma else [])]:
                self.marks[k.start] = (k.end, "u")
            self.marks[comma.start] = (comma.end, "w", "is not" if negative else "is")
            guard = next((k for k in tree.kids if k.kind == "IF_KW" and k.start > comma.start), None)
            if guard:
                self.marks[guard.start] = (guard.end, "w", "and")
            for k in self.nodes_in(tree):
                if not k.token or k.start <= comma.start or guard and k.start > guard.start:
                    continue
                if k.kind == "PIPE":
                    self.marks[k.start] = (k.end, "w", "or")
                x = rank.get(id(k))
                if k.kind in ("IDENT", "SELF_TYPE_KW", "CRATE_KW") and solid[x + 1].kind in ("COLON", "COLON2") and solid[x + 1].start == k.end:
                    after = solid[x + 1] if solid[x + 1].kind == "COLON2" else solid[x + 2]
                    if solid[x + 1].kind == "COLON2" or after.kind == "COLON" and after.start == solid[x + 1].end:
                        out.append((k, after))
        return out

    # ---- marks: signs that the flow view shows in place of the syntax ----
    def call_marks(self, call):
        """`.collect::<Vec<_>>()` shows as the name of the call and its arguments."""
        name, arguments, types = child(call, "NAME_REF"), child(call, "ARG_LIST"), child(call, "GENERIC_ARG_LIST")
        self.mark(child(call, "DOT"), "c")
        self.mark(name, "m")
        for k in [k for part in (types, arguments) if part for k in (part.kids[0], part.kids[1] if part is types else None, part.kids[-1]) if k and k.token]:
            self.mark(k, "c")
        chosen = self.place(name) in self.chooses and not args_of(call) and self.known and self.known.name(self.kinds.get((call.start, call.end), ""))
        if chosen:   # `collect()` says what it makes
            for k in self.nodes_in(types) if types else ():
                if k.token and k.kind != "WHITESPACE":
                    self.mark(k, "u")
            self.marks[arguments.kids[0].start] = (arguments.kids[0].end, "K", chosen)

    def mark(self, n, sign):
        self.marks[n.start] = (n.end, sign)

    def old_marks(self):
        """The marks that the flow gives to new code: here for deleted lines, which have no flow."""
        for n in self.nodes:
            if n.kind == "MATCH_EXPR" and self.usable(n):
                self.mark(child(n, "MATCH_KW"), "x")
            elif n.kind == "RETURN_EXPR":
                up = n.up
                while up and up.kind not in ("FN", "CLOSURE_EXPR") and not (up.kind == "BLOCK_EXPR" and up.a < up.b and child(up, "ASYNC_KW")):
                    up = up.up
                if up and up.kind == "FN":
                    self.mark(child(n, "RETURN_KW"), "r" if any(not k.token for k in n.kids) else "R")

    def column(self, offset):
        line = self.line(offset)
        return line, offset - self.starts[line - 1]

    def types(self):
        """Each explicit type of a variable: (the places of its names, the pattern, the type, start, end, place of `=` or 0)."""
        out = []
        for n in self.nodes:
            colon = child(n, "COLON") if n.kind in ("PARAM", "LET_STMT") else None
            pattern = colon and child_like(n, "_PAT")
            if not pattern:
                continue
            kind = next(k for k in n.kids if k.start >= colon.end and k.kind not in ("WHITESPACE", "COMMENT"))
            names = [k for k in self.nodes_in(pattern) if k.kind == "NAME" and k.up.kind == "IDENT_PAT"]
            equal = child(n, "EQ")
            out.append(([self.column(k.start) for k in names], "".join(self.text(pattern).split()), "".join(self.text(kind).split()),
                        self.at(colon.start), self.at(kind.end), self.at(equal.start) if equal else 0))
        return out

    def nodes_in(self, n):
        yield n
        for k in n.kids:
            yield from self.nodes_in(k)

    def formats(self):
        """Each macro argument that is a string, with its places and the arguments after it.

        (macro name, argument number, count of places without a name, count of arguments after it, can move, places, arguments, start)"""
        out = []
        for n in self.nodes:
            tree = child(n, "TOKEN_TREE") if n.kind == "MACRO_CALL" else None
            if not tree:
                continue
            parts, commas = [[]], []
            for k in tree.kids[1:-1]:
                if k.kind == "COMMA":
                    parts.append([])
                    commas.append(k)
                elif k.kind != "WHITESPACE":
                    parts[-1].append(k)
            if not parts[-1]:
                parts.pop()
            name = self.text(child(n, "PATH")).split("::")[-1]
            for i, part in enumerate(parts):
                if len(part) != 1 or part[0].kind != "STRING":
                    continue
                text, after = part[0], parts[i + 1:]
                holes = [(m.start(), m[1], m[2] or "") for m in HOLE.finditer(self.text(text)) if m[0][0] == "{" and m[0] != "{{"]
                own = [h for h in holes if not h[1] or h[1].isdigit()]
                named = [p for p in after if len(p) > 1 and p[1].kind == "EQ"]
                order = [int(h[1]) for h in own if h[1]]
                used = max([len(own) - len(order), *(x + 1 for x in order)])   # `{0}` can be there two times
                simple = self.raw[text.start:text.end].isascii() and not named and len(own) == len(after) and own and order in ([], sorted(set(order))) and len(order) in (0, len(own)) and not any(c in h[2] for h in holes for c in "$*")
                short = simple and all(p[0].a == p[-1].b and p[-1].end - p[0].start <= 40 and not any(k.kind == "COMMENT" for k in p) for p in after)
                record = None
                if short:
                    record = [[self.at(text.start + h[0] + 1) for h in own], [len(h[1]) for h in own], [[self.at(p[0].start), self.at(p[-1].end)] for p in after],
                              [self.at(commas[i].start), self.at(commas[len(parts) - 1].end if len(commas) >= len(parts) else after[-1][-1].end)]]
                out.append((name, i, used, len(after) - len(named), record, self.at(text.start), self.at(tree.end)))
        return out

    def syntax_marks(self):
        """The marks of definitions and patterns, for the whole file."""
        for n in self.nodes:
            if n.kind == "FN":   # the title of the card shows the name
                for k in n.kids:
                    if k.kind in ("PARAM_LIST", "RET_TYPE", "BLOCK_EXPR", "GENERIC_PARAM_LIST"):
                        break
                    if k.kind not in ("WHITESPACE", "COMMENT", "DOC_COMMENT", "ATTR"):
                        if self.marks.get(k.start, (0, ""))[1] != "y":   # an inner function has its name in its box
                            self.mark(k, "n")
                params = child(n, "PARAM_LIST")
                if params and not child(n, "GENERIC_PARAM_LIST"):
                    self.mark(params.kids[0], "p")
                    self.mark(params.kids[-1], "p")
                if params:   # the arguments and the result go in one line
                    solid = [k for k in params.kids if k.kind not in ("WHITESPACE", "COMMENT")]
                    if solid[-2].kind == "COMMA":
                        self.mark(solid[-2], "h")
                    self.patterns.append((params.start, (child(n, "RET_TYPE") or params).end))
            if n.kind == "RET_TYPE":
                self.mark(child(n, "THIN_ARROW"), ">")
            if n.kind == "ATTR":
                self.attribute(n)
            if n.kind in ("STRUCT", "ENUM", "UNION"):
                self.shape(n)
            if n.kind == "TRAIT":
                self.parameters(n)
                for k in n.kids:
                    if k.kind in ("VISIBILITY", "UNSAFE_KW", "CONST_KW", "AUTO_KW", "TRAIT_KW", "NAME") or k.kind == "GENERIC_PARAM_LIST" and k.a == k.b and k.end - k.start < 30:
                        self.mark(k, "n")
            if n.kind == "FN" and n.up.kind == "ASSOC_ITEM_LIST" and n.up.up.kind == "TRAIT" and child(n, "BLOCK_EXPR"):
                self.mark(child(n, "BLOCK_EXPR"), "B")   # the list of a trait shows no body: the method has its own card
            if n.kind in ("LET_STMT", "LET_EXPR") and child(n, "EQ"):
                self.mark(child(n, "LET_KW"), "l")
                self.mark(child(n, "EQ"), "=")
                closure = child(n, "CLOSURE_EXPR") if n.kind == "LET_STMT" else None
                if closure:   # `let name = |args|` is one line
                    self.patterns.append((n.start, (child(closure, "RET_TYPE") or child(closure, "PARAM_LIST")).end))
            elif n.kind == "RECORD_PAT_FIELD" and child(n, "COLON"):
                self.mark(child(n, "COLON"), ":")
            elif n.kind == "ATTR" or n.kind.endswith("_PAT") and not in_pattern(n) or n.kind == "PARAM_LIST" and n.up.kind == "CLOSURE_EXPR":
                self.patterns.append((n.start, n.end))
            if n.kind == "RECORD_EXPR_FIELD_LIST":   # the short fields `a, b, c` go in one line
                fields = [k for k in n.kids if not k.token and k.kind != "COMMENT"]
                self.patterns += [(x.start, y.end) for x, y in zip(fields, fields[1:]) if not child(x, "COLON") and not child(y, "COLON") and y.kind == x.kind == "RECORD_EXPR_FIELD"]
            if n.kind == "ATTR" and n.a < n.b:   # `#[derive(` … `,` `)]` on its own lines
                self.last_commas(n)
            if n.kind in ("RECORD_PAT_FIELD_LIST", "TUPLE_STRUCT_PAT", "TUPLE_PAT", "SLICE_PAT") and n.a < n.b:
                inner = [k for k in n.kids if k.kind not in ("WHITESPACE", "COMMENT")]
                if len(inner) > 1 and inner[-2].kind == "COMMA":
                    self.mark(inner[-2], "h")   # `a, b,` on its own lines is `a, b` in one line
        self.plain_words()

    def attribute(self, n):
        """`#[test]` is the label `test`. The names in a `derive` go to the list of the implementations."""
        meta = child_like(n, "META")
        path, tree = (child(meta, "PATH"), child(meta, "TOKEN_TREE")) if meta else (None, None)
        for k in n.kids:
            if k.kind in ("POUND", "BANG", "L_BRACK", "R_BRACK"):
                self.mark(k, "a")
        if path and tree and self.text(path) == "derive":
            self.mark(path, "D")
            self.mark(tree.kids[0], "a")
            self.mark(tree.kids[-1], "a")

    def parameters(self, n):
        """The type parameters that are too long for the title: `G` is on their first and last bracket."""
        generics = child(n, "GENERIC_PARAM_LIST")
        if not generics or generics.a == generics.b and generics.end - generics.start < 30:
            return
        self.patterns.append((generics.start, generics.end))
        self.last_commas(generics)
        self.marks[generics.start] = (generics.start + 1, "G")
        self.marks[generics.end - 1] = (generics.end, "G")

    def shape(self, n):
        """The marks of a type: the title shows its head, and each field is a name, a type and a visibility."""
        for k in n.kids:
            if k.kind in ("VISIBILITY", "STRUCT_KW", "ENUM_KW", "UNION_KW", "NAME") or k.kind == "GENERIC_PARAM_LIST" and k.a == k.b and k.end - k.start < 30:
                self.mark(k, "n")
        self.parameters(n)
        for part in self.nodes_in(n):
            if part.kind in ("RECORD_FIELD_LIST", "VARIANT_LIST"):
                for k in part.kids:
                    if k.kind == "COMMA":
                        self.mark(k, "h")
            if part.kind not in ("RECORD_FIELD", "TUPLE_FIELD", "VARIANT"):
                continue
            solid = [k for k in part.kids if k.kind not in ("WHITESPACE", "COMMENT", "DOC_COMMENT", "ATTR")]
            if part.kind == "RECORD_FIELD" and child(part, "COLON"):
                self.mark(child(part, "COLON"), "F")
            if part.kind != "VARIANT" and part.up.up is n:   # a field of a variant has the visibility of its type
                seen = child(part, "VISIBILITY")
                self.mark(seen or solid[0], "v" if seen else "o")
            if part.kind != "TUPLE_FIELD" and not child(part, "RECORD_FIELD_LIST") and not any(k.kind == "COMMENT" for k in self.nodes_in(part)):
                self.patterns.append((solid[0].start, solid[-1].end))

    def plain_words(self):
        """The operators of a condition are words, and a path shows only its last part, with the type before it."""
        self.quiet_marks()
        solid = [n for n in self.nodes if n.token and n.kind not in ("WHITESPACE", "COMMENT", "DOC_COMMENT")]
        rank = {id(n): k for k, n in enumerate(solid)}
        short = self.questions(solid, rank)
        quiet = {}   # the nodes with code that keeps its form

        def skipped(n):
            if id(n) not in quiet:
                quiet[id(n)] = n.kind in ("USE", "VISIBILITY", "ATTR", "MACRO_RULES", "MACRO_DEF", "EXTERN_CRATE") or bool(n.up) and skipped(n.up)
            return quiet[id(n)]

        def module(n):
            if n.kind in ("CRATE_KW", "SUPER_KW", "SELF_KW", "SELF_TYPE_KW"):   # the card shows the type `Self`
                return True
            known = self.modules.get(self.place(n)) if n.kind == "IDENT" else False
            name = self.text(n)
            return known if known is not None else name[0].islower() and name not in PRIMITIVES

        def write(token, end, word):
            self.marks.setdefault(token.start, (end, "w", word))

        paths = {}   # the first token of a path -> its tokens
        for k, n in enumerate(solid):
            if skipped(n):
                continue
            after, before = solid[k + 1] if k + 1 < len(solid) else None, solid[k - 1] if k else None
            if n.kind in WORDS and n.up.kind == "BIN_EXPR" or n.kind == "PIPE" and n.up.kind == "OR_PAT":
                write(n, n.end, WORDS.get(n.kind, "or"))
            elif n.kind == "BANG" and n.up.kind == "PREFIX_EXPR":
                write(n, n.end, "not")
            elif n.up.kind == "TOKEN_TREE" and after and before:   # the arguments of a macro are only tokens
                pair, operand = self.text(n) + self.text(after) if after.start == n.end else "", before.kind in OPERANDS or before.kind.endswith(("NUMBER", "_KW"))
                spaced = after.end < len(self.raw) and self.raw[n.start - 1] <= 32 and self.raw[after.end] <= 32
                if pair in PAIRS and operand and spaced and self.marks.get(before.start, (0, ""))[1] != "w":
                    write(n, after.end, PAIRS[pair])
                elif n.kind == "BANG" and not (operand and before.end == n.start) and before.kind != "DOLLAR" and after.start == n.end and after.kind in ("IDENT", "L_PAREN", "STAR", "TRUE_KW", "FALSE_KW", "SELF_KW"):
                    write(n, n.end, "not")
            double = n.kind == "COLON2" or n.kind == "COLON" and after and after.kind == "COLON" and after.start == n.end
            if double and before and before.end == n.start and before.kind in ("IDENT", "CRATE_KW", "SUPER_KW", "SELF_KW", "SELF_TYPE_KW") and not (k > 1 and solid[k - 2].kind == "DOLLAR"):
                last = after if n.kind == "COLON" else n
                if module(before) and solid[rank[id(last)] + 1].kind in ("IDENT", "SUPER_KW", "SELF_TYPE_KW"):
                    short.append((before, last))
        hidden = {}
        for name, colon in short:
            hidden[rank[id(name)]] = None
            hidden.update({k: None for k in range(rank[id(name)], rank[id(colon)] + 1)})
        for n in self.nodes:   # a pattern has the type of its value, so `Color::Red` is `Red`
            if n.kind == "PATH" and n.up.kind.endswith("_PAT") and child(n, "PATH") and not skipped(n):
                inside_ = [k for part in n.kids if part.kind in ("PATH", "COLON2") for k in self.nodes_in(part) if k.token and k.kind not in ("WHITESPACE", "COMMENT")]
                if not any(k.kind in ("L_ANGLE", "R_ANGLE") for k in inside_):
                    hidden.update({rank[id(k)]: None for k in inside_})
        for n in self.nodes:   # `<Item as AstNode>::can_cast` is `Item::can_cast`
            if n.kind in ("PATH_SEGMENT", "TYPE_ANCHOR") and n.kids[0].kind == "L_ANGLE" and not skipped(n) and not any(k.kind == "COMMENT" for k in self.nodes_in(n)):
                corner, name = child(n, "AS_KW") or n.kids[-1], next(k for k in n.kids if not k.token and k.kind != "WHITESPACE")
                if n.kids[-1].kind == "R_ANGLE" and name.kind == "PATH_TYPE":
                    hidden[rank[id(n.kids[0])]] = None
                    hidden.update({k: None for k in range(rank[id(corner)], rank[id(n.kids[-1])] + 1)})
        for k in sorted(hidden):
            self.marks[solid[k].start] = (solid[k].end, "q")
        # each name that stays has the full path, for a tap on it
        def top_of(n):   # the complete path of a token; the arguments in `Rc<…>` are not a part of it
            path = n
            while n.up and (n.up.kind in PATHS or n.up.kind == "TYPE_ANCHOR" or path.kind in PATHS and n.up.kind == "PATH_TYPE" and n.up.up.kind == "TYPE_ANCHOR"):
                n = path = n.up if n.up.kind != "PATH_TYPE" else n.up.up
            return n

        done = set()
        for k in sorted(hidden):
            if k in done:
                continue
            top, a, b = top_of(solid[k]), k, k
            if top.token:   # in the arguments of a macro
                while a and solid[a - 1].kind in PATH_TOKENS and solid[a - 1].end == solid[a].start:
                    a -= 1
                while solid[b + 1].kind in PATH_TOKENS and solid[b + 1].start == solid[b].end:
                    b += 1
                mine = list(range(a, b + 1))
            else:
                while a and solid[a - 1].start >= top.start:
                    a -= 1
                while b + 1 < len(solid) and solid[b + 1].end <= top.end:
                    b += 1
                mine = [x for x in range(a, b + 1) if top_of(solid[x]) is top]
            done.update(mine)
            full = "".join(" as " if solid[x].kind == "AS_KW" else self.text(solid[x]) for x in mine)
            for x in mine:
                if x not in hidden and solid[x].kind == "IDENT":
                    self.marks.setdefault(solid[x].start, (solid[x].end, "P", full))
        self.closure_words()
        self.join_short(solid, {**hidden, **{k: None for k, n in enumerate(solid) if self.marks.get(n.start, (0, ""))[1] == "u"}})

    def closure_words(self):
        """`find(|item| …)` is `find each item`, and a closure with no block of its own is `item → …`."""
        named = {id(self.named_closure(n)) for n in self.nodes if n.kind == "LET_STMT" and self.named_closure(n)}
        for n in self.nodes:
            if n.kind != "CLOSURE_EXPR" or id(n) in named:
                continue
            bars, inputs = [k for k in child(n, "PARAM_LIST").kids if k.kind == "PIPE"], [k for k in child(n, "PARAM_LIST").kids if k.kind == "PARAM"]
            if len(bars) != 2:
                continue
            word, below = self.inputs.get(id(n), (None, False))
            for k in n.kids:
                if k.kind == "MOVE_KW":
                    self.marks.setdefault(k.start, (k.end, "W", ""))
            unused = [k for k in inputs if self.text(k) == "_"]
            if unused and len(inputs) == 1:
                self.marks.setdefault(unused[0].start, (unused[0].end, "q"))
                inputs = []
            many = len(inputs) > 1 and not word
            first = word if word and inputs else "(" if many else "" if word or inputs else "→"
            last = "" if below or not inputs or child(n, "RET_TYPE") else ") →" if many else "→"
            self.marks.setdefault(bars[0].start, (bars[0].end, "W", first))
            self.marks.setdefault(bars[1].start, (bars[1].end, "W", last))

    def join_short(self, solid, hidden):
        """Code that is short after the change of its signs goes in one line; each part of a long condition goes in one line."""
        starts = [n.start for n in solid]

        def size(n):   # the characters that show
            a, b = bisect.bisect_left(starts, n.start), bisect.bisect_left(starts, n.end)
            return sum(solid[k].end - solid[k].start + (k > a and solid[k - 1].end < solid[k].start and k - 1 not in hidden) for k in range(a, b) if k not in hidden)

        def walk(n, inside):
            if n.token:
                return
            if not inside and n.kind in ONE_LINE:
                plain = not any(k.kind in ("BLOCK_EXPR", "MATCH_EXPR", "CLOSURE_EXPR", "COMMENT", "RECORD_EXPR") for k in self.nodes_in(n))
                if plain and size(n) <= COLS:
                    self.patterns.append((n.start, n.end))
                    inside = True
            if n.kind == "BIN_EXPR" and any(k.kind in ("AMP2", "PIPE2") for k in n.kids) and not inside:
                parts = [k for k in n.kids if k.kind not in ("WHITESPACE", "COMMENT")]
                for start, part in ((parts[0].start, parts[0]), (parts[1].start, parts[2])) if len(parts) == 3 else ():
                    logic = part.kind == "BIN_EXPR" and any(k.kind in ("AMP2", "PIPE2") for k in part.kids)   # its own parts have their lines
                    if not logic and not any(k.kind in ("BLOCK_EXPR", "MATCH_EXPR", "CLOSURE_EXPR", "COMMENT", "RECORD_EXPR") for k in self.nodes_in(part)) and size(part) <= 1.5 * COLS:
                        self.patterns.append((start, part.end))
            for k in n.kids:
                walk(k, inside)

        walk(self.nodes[0], False)

    def last_commas(self, n):
        """Hide each comma directly before a closing bracket."""
        solid = [k for k in n.kids if k.kind not in ("WHITESPACE", "COMMENT")]
        for k, after in zip(solid, solid[1:]):
            if k.kind == "COMMA" and after.kind in ("R_PAREN", "R_BRACK", "R_CURLY", "R_ANGLE"):
                self.mark(k, "h")
        for k in solid:
            self.last_commas(k)

    def signs(self):
        """{line: [[characters before, length, sign]]}, and for each line the spans of the patterns."""
        out, spans = {}, {}
        for start, (end, sign, *more) in sorted(self.marks.items()):
            place = self.at(start)
            out.setdefault(place >> 16, []).append([place & 65535, end - start, sign, *more])
        for start, end in self.patterns:
            a, b = self.at(start), self.at(end)
            for line in range(a >> 16, (b >> 16) + 1):
                spans.setdefault(line, []).append((a, b))
        return out, spans

    def usable(self, n):
        """A control expression that has its braces on their own lines."""
        if n.kind == "MATCH_EXPR":
            arms = child(n, "MATCH_ARM_LIST")
            return bool(arms) and arms.b > arms.a
        if n.kind == "LET_STMT":
            if self.named_closure(n):
                return True
            other = child(n, "LET_ELSE")
            return bool(other)
        if n.kind == "IF_EXPR":
            while n:
                if not all(open_block(k) for k in n.kids if k.kind == "BLOCK_EXPR"):
                    return False
                n = child(n, "IF_EXPR") if child(n, "ELSE_KW") else None
            return True
        if n.kind == "CLOSURE_EXPR":
            body = self.body_of(n)
            return open_block(body) or body.kind != "BLOCK_EXPR" and bool(self.controls(body))
        return open_block(child(n, "BLOCK_EXPR"))

    def head(self, start, end, value):
        """The ranges of a head, and the chains in it: each `&&` part of a condition can be a chain."""
        first = now = [[start, end]]
        more = []
        for part in self.parts(value) if value else []:
            for n in self.controls(part):
                if n.kind not in CHAIN or n.start < now[0][0]:
                    continue
                _, (span,), lanes, _ = self.chain_box(n, now[0][0])
                now[0][1] = span[1]   # the text before the first call of the chain
                now = [[n.end, end]]
                more.append([lanes, now])
        return first, more

    def parts(self, n):
        """The operands of `&&` and `||`, and the value of `let P = value`."""
        kids = [k for k in n.kids if not k.token]
        if n.kind == "BIN_EXPR" and (child(n, "AMP2") or child(n, "PIPE2")):
            return [p for k in kids for p in self.parts(k)]
        return [kids[-1]] if n.kind == "LET_EXPR" else [n]

    def box(self, n, start):
        """The box of a control expression. Its head goes from `start` to the opening brace."""
        if n.kind in CHAIN:
            return self.chain_box(n, start)
        if n.kind == "IF_EXPR":
            lanes, node, before = [], n, None
            while True:
                then, *other = [k for k in node.kids if k.kind == "BLOCK_EXPR"]
                flow, question = self.block(then), next(k for k in node.kids if not k.token)
                ranges, more = self.head(before.end - 1 if before else start, inside(then)[0], question)
                if before:
                    lanes.append(["else if", ranges, flow, ends(flow), [], more])
                else:
                    first = ranges, more
                    lanes.append(["yes", [], flow, ends(flow)])
                chained = child(node, "IF_EXPR")
                if chained and child(node, "ELSE_KW") and chained.start > then.end:
                    node, before = chained, then
                    continue
                if other:
                    flow = self.block(other[0])
                    lanes.append(["else", [], flow, ends(flow)])
                return ["if", first[0], lanes, 0, first[1]]
        if n.kind == "FN":
            self.boxed.add(id(n))
            self.mark(child(n, "FN_KW"), "y")
            return ["def", [[start, inside(child(n, "BLOCK_EXPR"))[0]]], [["", [], self.block(child(n, "BLOCK_EXPR")), False]]]
        if n.kind == "LET_STMT" and not self.named_closure(n):
            other = child(child(n, "LET_ELSE"), "BLOCK_EXPR")
            flow = self.block(other)
            value = next((k for k in reversed(n.kids) if not k.token and k.kind != "LET_ELSE"), None)
            ranges, more = self.head(start, inside(other)[0], value)
            return ["if", ranges, [["no match", [], flow, ends(flow)]], 0, more]
        if n.kind == "MATCH_EXPR":
            arms, lanes = child(n, "MATCH_ARM_LIST"), []
            self.mark(child(n, "MATCH_KW"), "x")
            ranges, more = self.head(start, inside(arms)[0], next(k for k in n.kids if not k.token))
            at, last = inside(arms)
            for arm in [k for k in arms.kids if k.kind == "MATCH_ARM"]:
                body = [k for k in arm.kids if not k.token and k.kind not in ("ATTR", "COMMENT", "MATCH_GUARD")][-1]
                if open_block(body):
                    flow = self.block(body)
                    lanes.append(["", [[at, inside(body)[0]]], flow, ends(flow)])
                elif self.controls(body):
                    flow = self.run([body], body.start, body.end)
                    lanes.append(["", [[at, body.start]], flow, ends(flow)])
                else:
                    lanes.append(["", [[at, self.line_note(arm.end, last)]], [], bool(self.exit_of(body))])
                at = self.line_note(arm.end, last) if lanes[-1][2] == [] else arm.end
            if self.raw[at:last].strip():
                lanes.append(["", [[at, last]], [], False])
            return ["match", ranges, lanes, 0, more]
        closure = self.named_closure(n) if n.kind == "LET_STMT" else n if n.kind == "CLOSURE_EXPR" else None
        if closure:
            self.boxed.add(id(closure))
            body = self.body_of(closure)
            a, b = inside(body) if open_block(body) else (body.start, body.end)
            flow = self.block(body) if open_block(body) else self.run([body], a, b)
            return ["fn" if closure is n else "def", [[start, a]], [["", [], flow, closure is n]]]
        block = child(n, "BLOCK_EXPR")
        flow, parts = self.block(block), [k for k in n.kids if not k.token and k.kind != "LABEL"]
        ranges, more = self.head(start, inside(block)[0], parts[-2] if len(parts) > 1 else None)
        return ["loop", ranges, [["", [], flow, ends(flow)]], 0, more]


def inside(block):
    """The first and the last place in the braces of a block."""
    body = child(block, "STMT_LIST") or block
    return body.start + 1, body.end - 1


def closure_of(call):
    return next((k for k in reversed(args_of(call)) if k.kind == "CLOSURE_EXPR"), None)


def args_of(call):
    return [k for k in child(call, "ARG_LIST").kids if not k.token]


def in_pattern(n):
    return n.up.kind.endswith("_PAT") or n.up.kind in ("RECORD_PAT_FIELD", "RECORD_PAT_FIELD_LIST")


def child(n, kind):
    return next((k for k in n.kids if k.kind == kind), None)


def child_like(n, end):
    return next((k for k in n.kids if k.kind.endswith(end)), None)


def open_block(block):
    """A block whose content has lines of its own."""
    if block is None or block.kind != "BLOCK_EXPR" or block.b - block.a < 2:
        return False
    body = child(block, "STMT_LIST") or block
    inside = [k for k in body.kids if not k.token]
    return all(k.a > block.a and k.b < block.b for k in inside)


def ends(flow):
    """True when no path goes past the end of the flow."""
    if not flow:
        return False
    last = flow[-1]
    if last[0] == "b":
        return bool(last[2])
    if last[0] == "chain":
        return bool(last[3])
    if last[0] in ("loop", "fn", "def"):
        return False
    return len(last[2]) > 1 and all(lane[3] for lane in last[2])
