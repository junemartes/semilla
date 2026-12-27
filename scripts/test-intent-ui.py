"""Exercise the hosted library and the embedded review in real browsers."""
import os
import re
import unittest

from playwright.sync_api import expect, sync_playwright

from intent_browser_fixture import IntentLibrary


class BrowserCase(IntentLibrary):
    def open_review(self, page):
        page.goto(self.url)
        expect(page.get_by_role("article")).to_have_count(1)
        repository = page.get_by_role("combobox", name="Repository")
        repository.select_option(label="Semilla")
        expect(repository).to_be_in_viewport()
        self.assertTrue(repository.evaluate("""element => {
            const style = getComputedStyle(element);
            const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
            return element.clientHeight - padding >= parseFloat(style.fontSize) * 1.5;
        }"""))
        self.assertTrue(page.locator("html").evaluate("e => e.scrollWidth <= e.clientWidth"))
        page.get_by_role("searchbox").fill("missing")
        expect(page.get_by_text("No intents match these filters.")).to_be_visible()
        page.get_by_role("searchbox").fill("Café")
        expect(page.locator("article a").first).to_have_attribute("href", "/intent/1/")
        page.goto(self.url + "/report/1")
        expect(page.locator(".pf-step").first).to_be_visible(timeout=20000)
        expect(page.get_by_role("combobox", name="Group by", exact=True)).to_have_value("statements")

    def fits(self, page):
        # The document and review can both scroll independently of a graph.
        for selector in ("html", "#intent-review", ".intent-tools", ".method-graphs"):
            self.assertTrue(page.locator(selector).evaluate("e => e.scrollWidth <= e.clientWidth + 1"), selector)

    def check_zoom(self, before, after, point, ratio):
        self.assertAlmostEqual(after["width"], before["width"] * ratio, delta=1)
        for axis, focus in zip(("x", "y"), point):
            self.assertAlmostEqual(after[axis] + (focus - before[axis]) * ratio, focus, delta=1)

    def exercise(self, case, width, height):
        mobile = width < 600
        with sync_playwright() as pw:
            for engine in (pw.chromium, pw.webkit):
                with self.subTest(engine=engine.name), engine.launch() as browser:
                    page = browser.new_page(viewport={"width": width, "height": height},
                                            is_mobile=mobile, has_touch=mobile)
                    errors = []
                    page.on("pageerror", lambda error: errors.append(str(error)))
                    self.open_review(page)
                    self.fits(page)
                    case(page)
                    self.assertEqual(errors, [])


class ReviewUI(BrowserCase):
    source = """pub struct Café { name: String, open: bool, tables: usize, customer_relationship_identifier_for_membership: usize }
impl Café {
    fn run(&self) -> bool {
        if self.open && self.tables > 0 {
            self.name.starts_with("A long string that extends beyond the edge of a narrow phone screen")
        } else {
            false
        }
    }
}
"""
    intent = '''step "Add a café and check the name only when it is open and there are tables." {
    add file "lib.rs"
}
'''

    def structure(self, page):
        page.get_by_role("combobox", name="Group by", exact=True).select_option("structure")
        panel = page.locator(".sg-panel")
        expect(panel.locator(".sg-node.current")).to_contain_text("struct Café")
        panel.locator(".st-panel > summary").click()
        expect(panel.locator(".st-code")).to_contain_text("struct Café")
        for width, height in [(360, 680), (1280, 800), (320, 550)]:
            page.set_viewport_size({"width": width, "height": height})
            page.wait_for_function("""() => {
                const box = document.querySelector('.sg-canvas');
                const nodes = [...box.querySelectorAll('.sg-node:not(.current)')];
                const columns = new Set(nodes.map(n => n.getBoundingClientRect().left));
                return columns.size === (innerWidth > 1000 ? 3 : 1) && box.scrollWidth <= box.clientWidth + 1;
            }""")
            expect(panel.locator(".st-code")).to_be_visible()
            field = panel.locator(".sg-node code").filter(has_text="customer_relationship")
            expect(field).to_be_visible()
            self.assertTrue(field.evaluate("e => e.scrollWidth <= e.clientWidth + 1"))
            self.assertTrue(panel.locator(".sg-node").evaluate_all("""cards => cards.every((card, i) =>
                cards.slice(i + 1).every(other => card.offsetLeft !== other.offsetLeft ||
                    card.offsetTop + card.offsetHeight <= other.offsetTop))"""))
            self.fits(page)

        panel.locator(".gf-toggle").click()
        page.set_viewport_size({"width": 568, "height": 300})
        link = panel.get_by_role("button", name="Source diff").first
        expect(link).to_be_in_viewport(ratio=0.9)
        link.click()
        expect(page.locator(".gf-full")).to_have_count(0)
        expect(page.locator("body")).not_to_have_css("overflow", "hidden")
        back = page.get_by_role("button", name="Back to graph")
        expect(back).to_be_in_viewport()
        back.click()
        expect(link).to_be_in_viewport()

    def file_view(self, page):
        page.get_by_role("combobox", name="Group by", exact=True).select_option("files")
        page.get_by_label("Search project").fill("run")
        page.locator(".pf-preview").tap()
        expect(page.locator(".mf-canvas svg")).to_be_visible()
        expect(page.get_by_label("Graph location")).to_contain_text("lib.rs")
        self.fits(page)
        page.locator(".pf-slot .pf-structure").tap()
        expect(page.locator(".sg-node.current")).to_contain_text("fn run")
        expect(page.locator(".sg-panel .mf-canvas svg")).to_be_visible()
        self.fits(page)

    def method(self, page):
        page.locator(".pf-statement > summary").tap()
        page.locator(".mf-canvas svg").wait_for()
        page.get_by_role("button", name="Full screen method").tap()
        section = page.locator(".mf-full")
        section.get_by_role("button", name="Fit whole method").click()
        for width, height in [(844, 320), (320, 550), (390, 720)]:
            page.set_viewport_size({"width": width, "height": height})
            page.wait_for_function("""() => {
                const canvas = document.querySelector('.mf-full .mf-canvas');
                const graph = canvas.querySelector('svg');
                const available = Math.min(1, (canvas.clientWidth - 4) / graph.viewBox.baseVal.width,
                    (canvas.clientHeight - 4) / graph.viewBox.baseVal.height);
                return canvas.clientHeight > innerHeight / 3 &&
                    Math.abs(graph.clientWidth - graph.viewBox.baseVal.width * available) < 2 &&
                    graph.clientHeight <= canvas.clientHeight;
            }""")
            expect(section.get_by_role("button", name="Restore method size")).to_be_in_viewport()
            self.fits(page)
        graph = section.locator("svg")
        box = section.locator(".mf-canvas").bounding_box()
        center = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        before = graph.bounding_box()
        section.get_by_role("button", name="Zoom out").click()
        self.check_zoom(before, graph.bounding_box(), center, .8)
        section.get_by_role("button", name="Zoom in").click()
        self.check_zoom(before, graph.bounding_box(), center, 1)
        section.get_by_role("button", name="Zoom in").click()
        zoomed = graph.bounding_box()
        self.assertGreater(zoomed["width"], before["width"])
        for width, height in [(844, 320), (375, 650)]:
            page.set_viewport_size({"width": width, "height": height})
            expect(section).to_have_css("width", f"{width}px")
            page.wait_for_function("""([x, y]) => {
                const canvas = document.querySelector('.mf-full .mf-canvas');
                const view = canvas.getBoundingClientRect();
                const graph = canvas.querySelector('svg').getBoundingClientRect();
                return Math.abs(view.x + view.width / 2 - graph.x - x) < 1 &&
                    Math.abs(view.y + view.height / 2 - graph.y - y) < 1;
            }""", arg=[center[0] - zoomed["x"], center[1] - zoomed["y"]], timeout=3000)
            self.assertAlmostEqual(graph.bounding_box()["width"], zoomed["width"], delta=1)
        section.get_by_role("button", name="Next changed node").click()
        expect(section.locator(".mf-node.selected")).to_be_in_viewport()
        section.get_by_role("button", name="Restore method size").click()
        page.get_by_role("button", name="Hide graph").click()
        expect(page.locator(".mf-canvas")).to_have_count(0)
        page.locator(".pf-files").get_by_role("button", name="Source diff").click()
        back = page.get_by_role("button", name="Back to graph")
        expect(back).to_be_in_viewport()
        code = page.locator(".statement .source")
        expect(code).to_be_visible()
        self.assertTrue(code.evaluate("e => e.scrollWidth <= e.clientWidth + 1"))
        back.click()
        expect(page.locator(".pf-files")).to_be_in_viewport()

    def test_rotate_expanded_method_and_read_source(self):
        self.exercise(self.method, 390, 720)

    def test_resize_structure_with_syntax_open(self):
        self.exercise(self.structure, 1280, 800)

    def test_follow_method_from_file_to_declaration_on_phone(self):
        self.exercise(self.file_view, 320, 550)


class StatementUI(BrowserCase):
    before = {"lib.rs": """pub(crate) fn launch() { run(); }

impl From {
    fn run() { work(); }
}
impl To {}
"""}
    source = """pub fn launch() { run(); }

impl From {}
impl To {
    fn run() { work(); }
}
"""
    intent = '''step "Expose the entry point." {
    replace { pub(crate) } => { pub }
}
step "Move run." {
    in impl { From } { move fn run to impl { To } }
}
'''

    def statements(self, page):
        panels = page.locator(".pf-statement")
        expect(panels).to_have_count(2)
        expect(panels.locator(".pf-owner")).to_have_text(["fn launch", "fn run"])
        expect(panels.first.locator(".pf-source")).to_have_text("Lines -1")
        expect(panels.last.locator(".pf-source")).to_contain_text("Moved")
        for panel in panels.all():
            panel.locator("summary").tap()
            expect(panel.locator(".mf-legend")).to_contain_text("No operation edits")
            expect(panel.locator(".mf-legend")).not_to_contain_text(re.compile("Added 0|Changed 0|Removed 0"))
            expect(panel.locator(".mf-legend .same")).to_have_text("Unchanged 1")
            panel.get_by_role("button", name="Hide graph").tap()
            expect(panel.locator(".mf-canvas")).to_have_count(0)
            panel.get_by_role("button", name="Show graph").tap()
            expect(panel.locator(".mf-canvas svg")).to_be_visible()
        page.get_by_role("button", name="Collapse all").click()
        expect(page.locator(".pf-statement[open]")).to_have_count(0)
        expect(page.locator(".pf-step > header")).to_have_count(2)
        self.fits(page)

    def test_move_and_visibility_edit_have_the_same_unchanged_graph(self):
        self.exercise(self.statements, 375, 750)


class PlaceUI(BrowserCase):
    original = """fn first() {
    start();
    do_it();
    end();
}

fn second() {
    other();
    prepare();
    do_it();
    cleanup();
    done();
}
"""
    third = """impl Third {
    fn third() {
        ready();
        do_it();
        finished();
    }
}
"""
    before = {"lib.rs": original, "other.rs": third}
    source = original.replace("do_it", "proceed").replace("prepare", "setup")
    extra = {"other.rs": third.replace("do_it", "proceed")}
    intent = '''step "Redirect all three calls." {
    rewrite { do_it } => { proceed }
}
step "Change setup." {
    replace { prepare } => { setup }
}
'''

    def places(self, page):
        panel = page.locator('[data-intent="1/1"]')
        expect(panel.locator("summary").first).to_contain_text("3 places")
        panel.locator("summary").first.click()
        expect(page.locator("details.pf-step")).to_have_count(0)
        expect(panel.locator("details")).to_have_count(0)
        picker = panel.get_by_role("combobox", name="Affected method")
        expect(picker.locator("option")).to_have_count(3)
        expect(panel.locator(".mf-canvas svg")).to_have_count(1)
        for index, name in [(0, "fn first"), (2, "fn third"), (1, "fn second")]:
            picker.select_option(str(index))
            expect(panel.locator(".mc-title")).to_contain_text(name)
            expect(panel.locator(".source-place")).to_contain_text(name)
            expect(panel.locator(".mf-canvas svg")).to_have_count(1)
        link = panel.get_by_role("button", name="Source diff · Place 2")
        link.click()
        body = page.locator('[data-statement="1/1"]')
        places = body.locator(".source-place")
        expect(places).to_have_count(3)
        second = places.nth(1)
        expect(second.locator(".place-bar")).to_be_in_viewport()
        expect(second.locator(".place-focus")).to_contain_text("proceed();")
        expect(second.locator("pre")).to_contain_text("setup();")
        expect(second.locator("pre")).not_to_contain_text("start();")
        second.get_by_role("button", name="Before", exact=True).click()
        expect(second.locator(".place-focus")).to_contain_text("do_it();")
        expect(second.locator("pre")).to_contain_text("prepare();")
        second.get_by_role("button", name="More context").click()
        expect(second.locator("pre")).to_contain_text("fn second()")
        second.get_by_role("button", name="Next", exact=True).click()
        expect(places.last.locator(".place-bar")).to_be_in_viewport()
        expect(places.last.locator("pre")).to_contain_text("ready();")
        expect(places.first.locator(".line.add mark")).to_have_text("proceed")
        expect(places.first.locator(".line.del mark")).to_have_text("do_it")
        body.get_by_role("button", name="Back to graph").click()
        expect(link).to_be_in_viewport()
        self.fits(page)

        page.get_by_role("combobox", name="Filter diff", exact=True).select_option("1/1")
        expect(second.locator("pre")).not_to_contain_text("setup();")
        second.get_by_role("button", name="Before", exact=True).click()
        expect(second.locator("pre")).not_to_contain_text("prepare();")
        page.get_by_role("combobox", name="Group by", exact=True).select_option("steps")
        page.get_by_role("searchbox", name="Search graph").fill("Place 2")
        match = page.locator(".rm-card.current")
        expect(match).to_contain_text("fn second")
        match.locator(".rm-label").click()
        expect(second.locator(".place-bar")).to_be_in_viewport()
        page.get_by_role("button", name="Back to step graph").click()
        expect(page.locator(".rm-map .pf-toolbar")).to_be_in_viewport()
        self.fits(page)

    def test_follow_each_occurrence_of_a_rewrite(self):
        self.exercise(self.places, 320, 600)


class NearbyUI(BrowserCase):
    original = """fn process() {
    let calls = before();
    let mut walk = events();
    while let Some(event) = walk.next() {
        calls.walk(event, || walk.skip());
    }
    finish();
    flush();
    keep();
    more();
    still_more();
    done();
}

fn other() {
    separate();
}
"""
    before = {"lib.rs": original}
    source = (original.replace("before()", "prepare()").replace("events()", "preorder()")
              .replace("skip()", "skip_subtree()").replace("done()", "completed()")
              .replace("separate()", "unrelated()"))
    intent = '''step "Prepare and walk." {
    replace { before() } => { prepare() }
    replace { events() } => { preorder() }
    replace { walk.skip() } => { walk.skip_subtree() }
    replace { done() } => { completed() }
    replace { separate() } => { unrelated() }
}
'''

    def nearby(self, page):
        panels = page.locator(".pf-statement")
        expect(panels).to_have_count(3)
        panel = panels.first
        expect(panel.locator("summary").first).to_contain_text("[1] [2] [3]")
        panel.locator("summary").first.click()
        expect(panel.locator(".source-place")).to_have_count(1)
        expect(panel.locator(".source-place .line.add mark")).to_have_text(["prepare", "preorder", "skip_subtree"])
        expect(panel.locator(".source-place")).to_contain_text("while let Some(event)")
        expect(panel.locator(".source-place")).not_to_contain_text("completed()")
        expect(panel.locator(".pf-method")).to_have_count(1)
        expect(panel.locator("details")).to_have_count(0)
        method = panel.locator(".method-flow")
        expect(method.locator(".mc-title")).to_contain_text("fn process")
        expect(method.locator(".mf-node.loop")).to_have_count(1)
        expect(method.locator(".mf-block.changed")).to_contain_text("L2–3")
        method.get_by_role("button", name="After", exact=True).click()
        context = method.locator(".mc-nearby")
        expect(context).to_contain_text("while let Some(event)")
        expect(context.locator(".target")).to_contain_text("calls.walk(event, || walk.skip_subtree());")
        method.locator(".mf-node.compact").filter(has_text="preorder").click()
        expect(context.locator(".target")).to_contain_text("preorder()")
        method.get_by_role("button", name="Before", exact=True).click()
        expect(context).to_contain_text("walk.skip()")
        expect(context).not_to_contain_text("skip_subtree")
        method.locator(".mf-node.compact").filter(has_text="events").click()
        method.get_by_role("button", name="Statement [2]").click()
        expect(page.locator("details.statement").first.locator(".source-place")).to_be_in_viewport()
        page.get_by_role("button", name="Back to graph").click()
        expect(method.locator(".mf-detail")).to_be_in_viewport()
        page.get_by_role("searchbox", name="Search statements").fill("[3]")
        expect(page.locator(".pf-statement")).to_have_count(1)
        self.fits(page)

    def test_group_by_source_and_follow_a_callback_in_its_method(self):
        self.exercise(self.nearby, 375, 700)


class GraphUI(BrowserCase):
    original = """fn collect() {
    xs.iter().enumerate().filter_map(|(id, él)| {
        if !él.ok { return None; }
        let value = él.read_a_value_from_the_long_expression();
        untouched();
        Some(S {
            value: él,
        })
    }).collect();
}
"""
    before = {"lib.rs": original, "other.rs": "fn check(){ if n > 0 { ok(); } }\n",
              "nested/same.rs": "fn caller(){ collect(); }\nfn untouched(){ run(|| { if ok { return 1; } 2 }); }\n"}
    source = original.replace("value: él", "item: id,\n            value: él")
    long_line = "prefix_" + "abcdefghij" * 25 + "_end"
    extra = {"other.rs": "fn check(){ if n >= 0 { ok(); } }\n", "notes.md": long_line + "\n"}
    intent = '''step "Add an item and accept zero." {
    in fn collect { add { item: id, } before { value: él } }
    rewrite { n > 0 } => { n >= 0 }
}
step "Add notes." {
    add file "notes.md"
}
'''

    def nested(self, page):
        page.locator(".pf-statement").first.locator("summary").first.click()
        method = page.locator(".pf-method").first
        expect(method.locator(".pf-flow")).to_contain_text("flow unchanged")
        method = method.locator(".method-flow")
        expect(method.locator(".mc-title")).to_contain_text("fn collect")
        expect(method.locator(".mc-title")).to_contain_text("lib.rs:1")
        expect(method.locator(".mf-node.entry")).to_have_count(2)
        method.get_by_role("button", name="Collapse nested callbacks").click()
        expect(method.locator(".mf-chain")).to_contain_text("iter → enumerate → filter_map → collect")
        expect(method.locator(".mf-edit")).to_have_text("item: id,")
        preview = method.locator(".mf-node.changed > text").all_text_contents()
        header = next(row for row in preview if "Some(S" in row)
        self.assertIn("+" + " " * (header.index("Some") + 3) + "item: id,", preview)
        self.assertEqual(sum("value: él" in row for row in preview), 1)
        self.assertFalse(any(row.startswith("− ") for row in preview))
        self.assertIn("xs.iter()", "".join(preview))
        self.assertIn("}).collect()", "".join(preview))
        self.assertTrue(method.locator(".mf-node.changed").evaluate("""node => {
            const box = node.querySelector('rect').getBoundingClientRect();
            return Array.from(node.querySelectorAll('text')).every(text => {
                const b = text.getBoundingClientRect();
                return box.left <= b.left && b.right <= box.right && box.top <= b.top && b.bottom <= box.bottom;
            });
        }"""))
        method.locator(".mf-node.changed > rect").click()
        expect(method.locator(".mf-detail mark")).to_have_text("item: id,")
        method.locator(".mf-callback").click()
        expect(method.locator(".mf-node.entry")).to_have_count(2)
        expect(method.locator(".mf-node.branch")).to_have_count(1)
        expect(method.locator(".mf-node.exit")).to_have_count(2)
        method.get_by_role("button", name="Before", exact=True).click()
        expect(method.locator(".mf-edit")).to_have_count(0)
        expect(method.locator(".mf-node.entry")).to_have_count(2)
        method.get_by_role("button", name="After", exact=True).click()
        expect(method.locator(".mf-edit")).to_have_count(2)
        method.get_by_role("button", name="Collapse nested callbacks").click()
        expect(method.locator(".mf-node.entry")).to_have_count(1)
        self.fits(page)

    def maps(self, page):
        page.get_by_role("button", name="Graph this step").first.click()
        page.locator(".rm-map .gf-toggle").click()
        expect(page.locator(".rm-map")).to_have_css("height", "680px")
        page.keyboard.press("Escape")
        expect(page.locator(".gf-full")).to_have_count(0)
        expect(page.locator("details.statement")).to_have_count(2)
        expect(page.locator(".rm-flows .pf-method")).to_have_count(2)
        expect(page.locator(".rm-flows .pf-nested")).to_have_text("1 callback")
        expect(page.locator(".rm-flows .pf-flow").last).to_have_text("Control flow changed")
        expect(page.locator(".rm-map")).to_contain_text("other.rs")
        find = page.get_by_role("searchbox", name="Search graph")
        find.fill("item: id,")
        expect(page.locator(".rm-card.current")).to_contain_text("add { item: id, }")
        page.get_by_role("button", name="Next match").click()
        expect(page.locator(".rm-card.current .rm-code")).to_contain_text("item: id,")
        page.get_by_role("checkbox", name="Changed lines").uncheck()
        expect(page.locator(".rm-code")).to_have_count(0)
        page.get_by_role("button", name="Whole diff").click()
        for panel in page.locator(".rm-flows .pf-method").all():
            panel.scroll_into_view_if_needed()
            expect(panel.locator(".mf-canvas svg")).to_be_visible()
        page.get_by_role("combobox", name="Filter diff", exact=True).select_option("")
        expect(page.locator("details.statement")).to_have_count(3)
        find.fill("notes.md")
        expect(page.locator(".rm-card.current")).to_contain_text("notes.md")
        page.locator(".rm-canvas").evaluate("e => e.scrollIntoView({block: 'center'})")
        find.fill(self.long_line)
        line = page.locator(".rm-card.current code")
        expect(line).to_have_text(self.long_line)
        expect(line).to_be_in_viewport()
        for width, height in [(360, 680), (1280, 800), (360, 680)]:
            page.set_viewport_size({"width": width, "height": height})
            self.assertTrue(page.locator(".rm-card").evaluate_all("""cards => {
                const sorted = cards.sort((a, b) => a.offsetTop - b.offsetTop);
                return sorted.every((card, i) => {
                    const parts = card.querySelectorAll('.rm-label, strong, code, span');
                    return [...parts].every(el => el.scrollWidth <= el.clientWidth + 1 &&
                        el.scrollHeight <= el.clientHeight + 1) &&
                        (!i || sorted[i - 1].offsetTop + sorted[i - 1].offsetHeight <= card.offsetTop);
                });
            }"""))
        page.get_by_role("combobox", name="Group by", exact=True).select_option("project")
        expect(page.locator(".rm-info")).to_contain_text("4 files")
        page.locator(".rm-map .gf-toggle").click()
        expect(page.locator(".rm-map")).to_have_css("height", "680px")
        page.locator(".rm-map .gf-toggle").click()
        expect(page.locator(".rm-map .mf-canvas")).to_have_count(0)
        page.get_by_role("button", name="Expand all", exact=True).click()
        expect(page.locator(".rm-map .mf-canvas")).to_have_count(0)
        find.fill("fn untouched")
        expect(page.locator(".rm-trail")).to_contain_text("nested › same.rs › fn untouched")
        panel = page.locator(".rm-info .pf-method").first
        panel.locator(".mf-callback").click()
        expect(panel.locator(".mf-node.entry")).to_have_count(2)
        page.get_by_role("button", name="Collapse", exact=True).click()
        expect(page.locator(".rm-map .mf-canvas")).to_have_count(0)
        self.fits(page)

    def follow(self, page):
        page.locator(".pf-statement").first.locator("summary").first.click()
        method = page.locator(".pf-method").first.locator(".method-flow:visible")
        expect(method.locator(".mf-node.entry")).to_have_count(2)
        if os.environ.get("SEMILLA_RUST_ANALYZER"):
            method.get_by_role("button", name="Symbols", exact=True).click()
            method.locator(".sym-browser .mc-call").filter(has_text="value").first.click()
            expect(method.locator(".sym-browser .mc-list").first).to_contain_text("Definitions · 1", timeout=20000)
            method.locator(".sym-browser .mc-link").first.click()
            expect(method.locator(".mc-row.target")).to_contain_text("let value")
            method.get_by_role("button", name="← Back").click()
            method.get_by_role("button", name="Flow", exact=True).click()
        method.get_by_role("button", name="Entry", exact=True).click()
        method.locator(".mf-routes button").first.click()
        expect(method.locator(".mf-node.selected")).to_have_class(re.compile("statement"))
        method.get_by_role("button", name="Source", exact=True).click()
        expect(method.locator(".mc-source")).to_contain_text("if !él.ok")
        expect(method.locator(".mc-row.new")).to_contain_text("item: id,")
        method.get_by_role("button", name="Before", exact=True).click()
        expect(method.locator(".mc-source")).not_to_contain_text("item: id,")
        method.get_by_role("button", name="After", exact=True).click()
        method.get_by_role("button", name="Full screen method").click()
        method.locator(".mc-call").filter(has_text="untouched").click()
        expect(page.locator(".mf-full:visible")).to_have_count(1)
        expect(method.locator(".mc-title")).to_contain_text("fn untouched")
        expect(method.locator(".mf-node.entry")).to_have_count(1)
        method.get_by_role("button", name="Restore method size").click()
        expect(page.locator("html")).not_to_have_css("overflow", "hidden")
        method.get_by_role("button", name="← Back").click()
        expect(method.locator(".mc-source")).to_be_visible()
        method.get_by_role("button", name="Links", exact=True).click()
        expect(method.locator(".mc-list").first).to_contain_text("fn untouched")
        method.locator(".mc-link").filter(has_text="fn caller").click()
        expect(method.locator(".mc-title")).to_contain_text("fn caller")
        expect(method.locator(".mc-row.target")).to_contain_text("collect()")
        method.get_by_role("button", name="← Back").click()
        method.get_by_role("button", name="Flow", exact=True).click()
        expect(method.locator(".mf-node.entry")).to_have_count(2)
        self.fits(page)

    def test_touch_scroll_and_pinch(self):
        # Chromium exposes real multi-touch input through CDP. A synthetic
        # DOM event cannot exercise native scrolling or pointer capture.
        with sync_playwright() as pw, pw.chromium.launch() as browser:
            page = browser.new_page(viewport={"width": 390, "height": 720}, is_mobile=True, has_touch=True)
            self.open_review(page)
            cdp = page.context.new_cdp_session(page)

            def gesture(canvas, pinch=None):
                box = canvas.bounding_box()
                x, y = box["x"] + box["width"] * .63, box["y"] + box["height"] * .58
                for i in range(13):
                    points = [{"x": x, "y": y - i * 10, "id": 0}]
                    if pinch:
                        radius = pinch[0] + (pinch[1] - pinch[0]) * i / 12
                        points = [{"x": x + side * radius, "y": y, "id": finger}
                                  for finger, side in enumerate((-1, 1))]
                    cdp.send("Input.dispatchTouchEvent", {"type": "touchMove" if i else "touchStart",
                                                          "touchPoints": points})
                cdp.send("Input.dispatchTouchEvent", {"type": "touchEnd", "touchPoints": []})
                return x, y

            page.get_by_role("combobox", name="Group by", exact=True).select_option("steps")
            canvas = page.locator(".rm-canvas")
            canvas.evaluate("e => e.scrollIntoView({block: 'center'})")
            view = page.evaluate("scrollY")
            gesture(canvas)
            page.wait_for_function("() => document.querySelector('.rm-canvas').scrollTop > 80", timeout=3000)
            self.assertEqual(page.evaluate("scrollY"), view)
            canvas.evaluate("e => e.scrollTop = e.scrollHeight")
            gesture(canvas)
            page.wait_for_function("start => scrollY > start + 80", arg=view, timeout=3000)

            page.locator(".gf-toggle").click()
            stage = canvas.locator(".rm-stage")
            # Pinch at the bottom of the map, then reverse at the same off-center point.
            canvas.evaluate("e => e.scrollTop = e.scrollHeight")
            before = stage.bounding_box()
            point = gesture(canvas, (90, 54))
            self.check_zoom(before, stage.bounding_box(), point, .6)
            point = gesture(canvas, (54, 90))
            self.check_zoom(before, stage.bounding_box(), point, 1)
            page.locator(".gf-toggle").click()

            page.get_by_role("combobox", name="Group by", exact=True).select_option("statements")
            page.locator(".pf-statement > summary").first.click()
            method = page.locator(".pf-method").first
            canvas = method.locator(".mf-canvas")
            canvas.locator("svg").wait_for()
            method.get_by_role("button", name="Fit whole method").click()
            canvas.evaluate("e => e.scrollIntoView({block: 'center'})")
            view = page.evaluate("scrollY")
            gesture(canvas)
            page.wait_for_function("start => scrollY > start + 80", arg=view, timeout=3000)
            page.set_viewport_size({"width": 720, "height": 390})
            page.wait_for_function("""() => {
                const canvas = document.querySelector('.mf-canvas');
                return canvas.scrollHeight === canvas.clientHeight;
            }""", timeout=3000)

    def test_follow_source_calls_callers_and_edges(self):
        self.exercise(self.follow, 390, 720)

    def test_callback_diff_and_local_exits(self):
        self.exercise(self.nested, 390, 720)

    def test_step_and_project_graphs(self):
        self.exercise(self.maps, 360, 680)


class LanguageUI(BrowserCase):
    """The review of Python and TypeScript: a graph for each function, its symbols, and no compiled check."""
    before = {"app/read.py": "def read(handle):\n    data = handle.read()\n    return data\n",
              "web/queue.ts": "export class Queue {\n  push(item: string) {\n    this.items.push(item)\n  }\n}\n"}
    source = "struct Café;\n"
    extra = {"app/read.py": "def read(handle):\n    try:\n        data = handle.read()\n"
                            "    finally:\n        handle.close()\n    return data\n",
             "web/queue.ts": "export class Queue {\n  push(item: string) {\n    if (this.full) {\n      return\n    }\n"
                             "    this.items.push(item)\n  }\n}\n"}
    intent = '''step "Close the file when the read fails." {
    file "app/read.py" {
        wrap { data = handle.read() } => {
            try:
                …
            finally:
                handle.close()
        }
    }
}
step "Do not add an item to a full queue." {
    file "web/queue.ts" { in fn push { add { if (this.full) { return } } before { this.items.push(item) } } }
}
step "Name the shop." { add file "lib.rs" }
'''

    def graphs(self, page):
        panels = page.locator(".pf-statement")
        expect(panels).to_have_count(3)
        expect(panels.nth(0).locator(".pf-owner")).to_have_text("fn read")
        expect(panels.nth(1).locator(".pf-owner")).to_have_text("fn push")
        for number, code in enumerate(("handle.close()", "if (this.full)")):
            panel = panels.nth(number)
            panel.locator("summary").first.click()
            expect(panel.locator(".mf-canvas svg")).to_be_visible()
            expect(panel.locator(".mf-canvas")).to_contain_text(code)
        self.symbols(panels.nth(0), "SEMILLA_TY", ".py", "data", "Unknown", "data = handle.read()")
        self.symbols(panels.nth(1), "SEMILLA_TSC", ".ts", "item", "item: string", "push(item: string) {")
        # A mark of the layout is no text of a file.
        self.assertNotRegex(page.content(), "[\\U0010FFFE\\U000EFFFE\\U000EFFFF]")
        self.fits(page)

    def symbols(self, panel, variable, suffix, name, summary, definition):
        """The pane shows the type of a name and leads to its definition, or it says that the language has no server."""
        method = panel.locator(".method-flow:visible")
        tab = method.get_by_role("button", name="Symbols", exact=True)
        if not self.catalog.symbols.programs:
            expect(tab).to_have_count(0)
            return
        tab.click()
        browser = method.locator(".sym-browser")
        if not os.environ.get(variable):
            expect(browser).to_contain_text(f"no language server for {suffix} files")
            return
        browser.locator(".mc-call").filter(has_text=re.compile(f"^{name}$")).last.click()
        expect(browser.locator(".sym-summary")).to_contain_text(summary, timeout=20000)
        expect(browser.locator(".mc-list").first).to_contain_text("Definitions · 1")
        browser.locator(".mc-link").first.click()
        expect(method.locator(".mc-row.target")).to_contain_text(definition)

    def test_graphs_of_python_and_typescript(self):
        self.exercise(self.graphs, 1000, 800)


if __name__ == "__main__":
    unittest.main()
