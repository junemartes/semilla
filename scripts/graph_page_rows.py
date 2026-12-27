"""The browser tests that give the page its rows: each change shows, and each sign is at its place."""
import html
import re

from playwright.sync_api import expect

from graph_page_case import CHECKS, PageCase

# A row is [kind, indent, HTML, signs]. These are the kinds.
SAME, ADDED, REMOVED, MOVED = 0, 1, 2, 4
OTHER_TAG = re.compile(r"<(?!/?(?:ins|del)\b)[^>]*>")
CHANGED = ":is(.line.added, .line.removed)"


def units(text, part):
    """The position of a part of a text, in UTF-16 units."""
    return len(text[:text.index(part)].encode("utf-16-le")) // 2


def head(kind, code, *words):
    """A row of the head of an item. The title can show these words of it."""
    text = html.unescape(re.sub("<[^>]*>", "", code))
    return [kind, 0, code, [[text.index(word), len(word), "n"] for word in words]]


def function(*rows):
    """The rows and the boxes of a function with this head."""
    last = len(rows)
    return [*rows, [SAME, 1, "call();"], [SAME, 0, "}"]], [[0, last - 1], [["b", [last, last], 0]], [], []]


def type_of(*rows):
    """The rows of a type with this head. A type has no boxes."""
    return [*rows, [SAME, 1, "last: u8,", [[4, 1, "F"], [8, 1, "h"]]], [SAME, 0, "}"]], None


class RowCase(PageCase):
    def start(self):
        page = self.open(self.serve())
        page.evaluate(CHECKS)
        return page

    def put(self, page, rows, flow=None):
        """Show the rows as a card, and run the checks of a card on it."""
        self.assertEqual(page.evaluate("card => GraphChecks.showRows(...card)", [rows, flow]), [])

    def marked(self, page, selector):
        """The texts of the elements of the card, with only the marks of the changes in them."""
        texts = page.locator(f".card {selector}").evaluate_all("all => all.map(element => element.innerHTML)")
        return [re.sub(r"\s+", " ", html.unescape(OTHER_TAG.sub("", text))).strip() for text in texts]


class Changes(RowCase):
    """The page hides no change."""

    def check_heads(self, cases):
        """A case has a card, its title, and its changed lines."""
        page = self.start()
        for card, title, lines in cases:
            with self.subTest(card=card):
                self.put(page, *card)
                self.assertEqual(self.marked(page, "h2"), [title])
                self.assertEqual(self.marked(page, CHANGED), lines)

    def test_the_title_marks_the_changed_words_of_a_function(self):
        self.check_heads([
            *((function(head(ADDED, f"<ins>{word}</ins> fn size() {{", word, "fn", "size")),
               f"<ins>{word}</ins> fn trim", [f"<ins>{word}</ins> fn size()"])
              for word in ("async", "unsafe", "const", 'extern "C"')),
            (function(head(ADDED, "<ins>pub(super)</ins> fn size() {", "pub(super)", "fn", "size")),
             "<ins>parent</ins> fn trim", ["<ins>pub(super)</ins> fn size()"]),
            (function(head(ADDED, "pub<ins>(crate)</ins> fn size() {", "pub(crate)", "fn", "size")),
             "<ins>crate</ins> fn trim", ["pub<ins>(crate)</ins> fn size()"]),
            (function(head(REMOVED, "<del>pub</del> fn size()", "pub", "fn", "size"),
                      head(SAME, "fn size() {", "fn", "size")),
             "<del>public</del> fn trim", ["<del>pub</del> fn size()"]),
            (function(head(REMOVED, "fn <del>size</del>()", "fn", "size"),
                      head(ADDED, "fn <ins>count</ins>() {", "fn", "count")),
             "fn <del>size</del> <ins>count</ins>", ["fn <del>size</del>()", "fn <ins>count</ins>()"]),
        ])

    def test_the_text_marks_the_other_parts_of_the_head_of_a_function(self):
        plain = head(SAME, "fn size() {", "fn", "size")
        self.check_heads([
            (function(head(ADDED, "fn size&lt;<ins>T</ins>&gt;() {", "fn", "size")),
             "fn trim", ["<<ins>T</ins>>()"]),
            (function(head(ADDED, "fn size() <ins>-&gt; u8</ins> {", "fn", "size")),
             "fn trim", ["() <ins>-> u8</ins>"]),
            (function(head(SAME, "fn size()", "fn", "size"), [SAME, 0, "where"], [ADDED, 1, "T: <ins>Copy</ins>,"],
                      [SAME, 0, "{"]), "fn trim", ["T: <ins>Copy</ins>,"]),
            (function([ADDED, 0, "#[inline]", [[0, 9, "u"]]], plain), "fn trim", ["#[inline]"]),
            (function([REMOVED, 0, "#[inline] // It is short.", [[0, 9, "u"]]], plain), "fn trim", ["#[inline]"]),
            (function(head(ADDED, "fn size() {", "fn", "size")), "fn trim", ["fn size()"]),
        ])

    def test_the_title_marks_the_changed_words_of_a_type(self):
        self.check_heads([
            (type_of(head(ADDED, "<ins>pub</ins> struct Bag {", "pub", "struct", "Bag")),
             "<ins>public</ins> struct Bag", ["<ins>pub</ins> struct Bag"]),
            (type_of(head(REMOVED, "<del>pub</del> struct Bag", "pub", "struct", "Bag"),
                     head(SAME, "struct Bag {", "struct", "Bag")),
             "<del>public</del> private struct Bag", ["<del>pub</del> struct Bag"]),
            (type_of(head(REMOVED, "<del>struct</del> Bag", "struct", "Bag"),
                     head(ADDED, "<ins>union</ins> Bag {", "union", "Bag")),
             "private <del>struct</del> <ins>union</ins> Bag", ["<del>struct</del> Bag", "<ins>union</ins> Bag"]),
            (type_of(head(ADDED, "struct Bag&lt;T<ins>: Copy</ins>&gt; {", "struct", "Bag", "<T: Copy>")),
             "private struct Bag<ins><T: Copy></ins>", ["struct Bag<T<ins>: Copy</ins>>"]),
            (([head(ADDED, "<ins>unsafe</ins> trait Bag {", "unsafe", "trait", "Bag"), [SAME, 0, "}"]], None),
             "private <ins>unsafe</ins> trait Bag", ["<ins>unsafe</ins> trait Bag"]),
        ])

    def test_the_text_marks_the_other_parts_of_the_head_of_a_type(self):
        plain = head(SAME, "struct Bag {", "struct", "Bag")
        long = head(ADDED, "<ins>pub</ins> struct Bag&lt;", "pub", "struct", "Bag")
        long[3].append([14, 1, "G"])
        self.check_heads([
            (type_of([ADDED, 0, "#[derive(Debug<ins>, Clone</ins>)]", [[0, 1, "a"], [1, 1, "a"], [2, 6, "D"],
                                                                      [8, 1, "a"], [21, 2, "a"]]], plain),
             "private struct Bag", ["Debug<ins>, Clone</ins>"]),
            (type_of([ADDED, 0, "#[repr(C)]", [[0, 2, "a"], [9, 1, "a"]]], plain), "private struct Bag", ["repr(C)"]),
            (type_of(head(SAME, "struct Bag", "struct", "Bag"), [SAME, 0, "where"], [ADDED, 1, "T: <ins>Copy</ins>,"],
                     [SAME, 0, "{"]), "private struct Bag", ["T: <ins>Copy</ins>,"]),
            (type_of(long, [ADDED, 1, "T: <ins>Copy</ins>,"], [SAME, 0, "&gt; {", [[0, 1, "G"]]]),
             "<ins>public</ins> struct Bag", ["T: <ins>Copy</ins>,", "<ins>pub</ins> struct Bag"]),
            (([head(REMOVED, "struct Bag<del>;</del>", "struct", "Bag"),
               head(ADDED, "struct Bag <ins>{}</ins>", "struct", "Bag")], None),
             "private struct Bag", ["struct Bag<del>;</del>", "struct Bag <ins>{}</ins>"]),
        ])

    def test_the_title_marks_the_changed_words_of_an_item_that_moves(self):
        page = self.start()
        flow = [[], [["b", [0, 0], 0]], [], []]
        for word, boxes, title in (("fn", flow, "fn"), ("struct", None, "private struct")):
            same = head(MOVED, f"{word} trim {{", word, "trim")
            new = head(ADDED, f"<ins>pub(crate)</ins> {word} trim {{", "pub(crate)", word, "trim")
            gone = head(REMOVED, f"<del>pub</del> {word} trim {{", "pub", word, "trim")
            for before, after, expected in ((same, new, f"<ins>crate</ins> {word} trim"),
                                            (gone, same, f"<del>public</del> {title} trim"),
                                            (same, same, f"{title} trim")):
                with self.subTest(expected=expected):
                    problems = page.evaluate("ends => GraphChecks.showMove(...ends)", [[before], [after], boxes])
                    self.assertEqual(problems, [])
                    self.assertEqual(self.marked(page, "h2"), [expected])

    def test_a_field_marks_its_changed_visibility(self):
        page = self.start()
        colon = [[5, 1, "F"], [9, 1, "h"]]
        self.put(page, [head(SAME, "struct Bag {", "struct", "Bag"),
                        [ADDED, 1, "<ins>pub</ins> a: u8,", [[0, 3, "v"], *colon]],
                        [ADDED, 1, "pub<ins>(crate)</ins> b: u8,", [[0, 10, "v"], [12, 1, "F"], [16, 1, "h"]]],
                        [REMOVED, 1, "<del>pub</del> c: u8,", [[0, 3, "v"], *colon]],
                        [SAME, 1, "pub d: u8,", [[0, 3, "v"], *colon]], [SAME, 0, "}"]])
        self.assertEqual(self.marked(page, ".field .visibility"),
                         ["<ins>public</ins>", "<ins>crate</ins>", "<del>public</del>", "public"])

    def test_the_marks_of_the_title_have_the_text_color_of_the_screen(self):
        page = self.start()
        self.put(page, *function(head(ADDED, "<ins>pub</ins> fn size() {", "pub", "fn", "size")))
        colors = page.locator("body, .card h2 ins").evaluate_all("all => all.map(one => getComputedStyle(one).color)")
        self.assertEqual(colors[0], colors[1])
        expect(page.locator(".card h2 small")).to_have_css("opacity", "1")

    def test_a_trait_shows_each_changed_row_of_a_body(self):
        page = self.start()
        self.put(page, [
            head(SAME, "trait Bag {", "trait", "Bag"),
            [ADDED, 1, "fn size(&amp;self) {", [[0, 2, "n"], [3, 4, "n"], [15, 90, "B"]]],
            [SAME, 2, "call();"],
            [ADDED, 2, "Kind::call();"],
            [SAME, 1, "}"],
            [SAME, 0, "}"],
        ])
        self.assertEqual(self.marked(page, "h2"), ["private trait Bag"])
        self.assertEqual(self.marked(page, CHANGED), ["size", "(&self)", "Kind::call()"])
        expect(page.locator(".card .whole .field")).to_have_count(2)

    def test_the_end_of_a_block_shows_when_only_its_place_has_a_change(self):
        page = self.start()
        first, last = head(SAME, "fn size() {", "fn", "size"), [SAME, 0, "}"]
        self.put(page, [first, [SAME, 1, "if a {"], [SAME, 2, "b();"], [REMOVED, 1, "}"], [SAME, 2, "c();"],
                        [ADDED, 1, "}"], last],
                 [[0, 0], [["if", [1, 1], [["yes", [], [["b", [2, 4], 0]], 0]], 0]], [], []])
        self.assertEqual(self.marked(page, CHANGED), ["}", "1 changed block end in the code"])
        page.locator(".card .outside").tap()
        expect(page.locator(".card .views .on")).to_have_text("Code")
        self.put(page, [first, [ADDED, 1, "{"], [SAME, 2, "b();"], [ADDED, 1, "}"], [SAME, 1, "c();"], last],
                 [[0, 0], [["b", [1, 4], 0]], [], []])
        self.assertEqual(self.marked(page, CHANGED), ["{", "}"])
        self.put(page, [first, [ADDED, 1, "if a {"], [SAME, 2, "b();"], [ADDED, 1, "}"], last],
                 [[0, 0], [["if", [1, 1], [["yes", [], [["b", [2, 2], 0]], 0]], 0]], [], []])
        self.assertEqual(self.marked(page, CHANGED), ["if a"])


class Signs(RowCase):
    """The signs, the arrows, and the marks at the places of the rows."""

    def test_a_break_with_a_label_leaves_the_loop_with_this_label(self):
        page = self.open(self.serve(), "twins")
        heads = page.locator(".card .loop.exit > .head")
        expect(heads).to_have_count(1)
        expect(heads).to_contain_text("'first: for (i, first)")

    def test_a_continue_starts_before_the_label_of_its_way(self):
        page = self.open(self.serve(), "twins")
        way = page.locator(".card .way.short", has_text="continue")
        label = way.locator(".way-label").bounding_box()["x"]
        starts = page.locator(".card .loop:not(.exit) > svg").evaluate(
            """svg => [...svg.querySelector('path').getAttribute('d').matchAll(/M([\\d.]+) [\\d.]+H/g)]
                 .map(([, x]) => svg.getBoundingClientRect().left + Number(x) * SemillaGraph.camera.camera.scale)""")
        self.assertEqual([start < label + 9 for start in starts], [True])

    def test_a_return_of_a_closure_has_no_arrow_below_a_long_pattern(self):
        page = self.start()
        rows = [head(SAME, "fn size() {", "fn", "size"), [SAME, 1, "match a {"], [SAME, 2, "Kind::Link("],
                [SAME, 3, "name,"], [SAME, 2, ") =&gt; return name,"], [SAME, 1, "}"], [SAME, 0, "}"]]
        for inner, arrows in (([], 1), ([4], 0)):
            self.put(page, rows, [[0, 0], [["match", [1, 1], [["", [2, 4], [], 1]], 0]], inner, []])
            expect(page.locator(".card .return-arrows polygon")).to_have_count(arrows)

    def test_the_preview_of_a_member_stays_when_the_member_opens(self):
        page = self.open(self.serve())
        previews = page.locator(".card .preview")
        show = "([item]) => SemillaGraph.focus.show({ item: SemillaGraph.project.items[item] }, { keep: 0 })"
        open_all = """([item]) => SemillaGraph.project.items[item].members.filter(member => member.changed)
            .forEach(member => SemillaGraph.card.cardHtml({ member }))"""
        for item in page.evaluate("SemillaGraph.project.items.filter(item => item.size).map(item => [item.id])"):
            page.evaluate(show, item)
            before = previews.all_inner_texts()
            page.evaluate(open_all, item)
            page.evaluate(show, item)
            self.assertEqual(previews.all_inner_texts(), before)

    def test_the_preview_of_a_function_has_its_name_and_its_arguments(self):
        page = self.start()
        opening, closing = head(ADDED, "fn size(a: u8,", "fn", "size"), [ADDED, 0, ") {", [[0, 1, "p"]]]
        opening[3].append([7, 1, "p"])
        self.put(page, *function(opening, [ADDED, 1, "b: u8,"], closing))
        self.show(page, "Shelf", "item")
        preview = page.locator(".card .member", has_text="fn trim").locator(".preview .line")
        expect(preview).to_have_text(["fn size(a: u8,", "b: u8,)"])

    def test_an_argument_shows_only_in_the_part_with_its_place(self):
        page = self.start()
        row = [SAME, 0, 'a("{}", b) + c', [[3, 2, "f", [[0, 8, 9]]], [6, 3, "g"]]]
        for part, text in (([0, 10], 'a("b")'), ([11], "+ c")):
            found = page.evaluate("row => GraphChecks.textsOf(...row)", [[row], {"part": part}, ".line"])
            self.assertEqual(found, [text])

    def test_a_list_keeps_its_mark_after_a_hidden_line_of_an_example(self):
        page = self.start()
        rows = [[SAME, 0, "/// -     # use a;"], [SAME, 0, "///       b();"]]
        found = page.evaluate("rows => GraphChecks.textsOf(rows, {}, '.list-mark, .line')", rows)
        self.assertEqual(found, ["•", "b();"])

    def test_a_changed_number_of_a_list_keeps_its_point(self):
        page = self.start()
        rows = [[REMOVED, 0, "// <del>2</del>. Go."], [ADDED, 0, "// <ins>1</ins>. Go."]]
        found = page.evaluate("rows => GraphChecks.textsOf(rows, {}, '.list-mark, .line')", rows)
        self.assertEqual(found, ["2. Go.", "1. Go."])

    def test_the_other_rows_of_a_card_with_moved_rows_have_no_punctuation(self):
        page = self.start()
        rows = [[SAME, 0, "loop {"], [MOVED, 1, "a();"], [SAME, 1, "b();"], [SAME, 0, "}"],
                [REMOVED, 0, "while c {"], [REMOVED, 1, "d();"], [REMOVED, 0, "}"]]
        found = page.evaluate("rows => GraphChecks.textsOf(rows, {}, '.line')", rows)
        self.assertEqual(found, ["loop", "a()", "b()", "while c", "d()"])

    def test_the_overview_has_the_color_of_a_changed_attribute(self):
        page = self.start()
        self.put(page, [head(SAME, "struct Bag {", "struct", "Bag"),
                        [ADDED, 1, "#[serde(skip)]", [[0, 2, "a"], [13, 1, "a"]]],
                        [SAME, 1, "last: u8,", [[4, 1, "F"], [8, 1, "h"]]], [SAME, 0, "}"]])
        marks = page.locator(".card .overview i").evaluate_all("marks => marks.map(mark => mark.className)")
        self.assertEqual(marks, ["added"])

    def test_the_boxes_in_a_closure_have_the_font_of_the_code(self):
        page = self.start()
        question = ["if", [2, 2], [["yes", [], [["b", [3, 3], 0]], 0]], 0]
        self.put(page, [head(SAME, "fn size() {", "fn", "size"), [SAME, 1, "let f = || {"], [SAME, 2, "if a {"],
                        [SAME, 3, "b();"], [SAME, 2, "}"], [SAME, 1, "};"], [SAME, 0, "}"]],
                 [[0, 0], [["def", [1, 1], [["", [], [question], 0]], 0]], [], []])
        fonts = page.locator(".card .way").evaluate_all("ways => ways.map(way => getComputedStyle(way).font)")
        self.assertEqual(len(fonts), 2)
        self.assertEqual(len(set(fonts)), 1)

    def test_the_positions_of_a_row_count_utf_16_units(self):
        text = 'say("é\t🙂)", left != right); // é\t🙂 *end*'
        html = 'say("é\t🙂)", <a v=2>left</a> != <ins><a v=3>right</a></ins>); // é\t🙂 *end*'
        row = [1, 0, html, [[units(text, "!="), 2, "w", "is not"]]]
        print_name = 'print!("🙂 {}", name);'
        name = units(print_name, "name")
        argument = [0, 0, print_name, [[units(print_name, "{"), 2, "f", [[0, name, name + 4]]],
                                       [name, 4, "g"]]]
        cases = [
            ([row], {}, ".line", ['say("é\t🙂)", left is not right); é\t🙂 end']),
            ([row], {}, "a[v], .logic-word, ins, .md-italic", ["left", "is not", "right", "right", "end"]),
            ([argument], {}, ".argument", ["name"]),
            ([[1, 0, "'🙂'.clone()", [[5, 7, "u"]]]], {}, ".line", ["'🙂'.clone()"]),
            ([[0, 0, 'say("a",'], [0, 0, '"🙂")?', [[0, 4, "g"]]]], {}, ".line", ['say("a",)?']),
            ([[0, 0, 'say("🙂") + last']], {"part": [0, 9]}, ".line", ['say("🙂")']),
            ([[0, 0, '"🙂" x']], {"part": [5]}, ".line", ["x"]),
            ([[0, 0, '#[doc = "🙂"]'], [0, 0, "struct Name;"]], {"library": True}, ".line", ["struct Name"]),
        ]
        page = self.start()
        for rows, how, selector, expected in cases:
            with self.subTest(rows=rows, selector=selector):
                found = page.evaluate("row => GraphChecks.textsOf(...row)", [rows, how, selector])
                self.assertEqual(found, expected)
