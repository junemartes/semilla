"""Exercise the hosted library and the embedded review in real browsers."""
import os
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
        expect(page.locator("details.statement").first).to_be_visible(timeout=20000)
        expect(page.get_by_role("combobox", name="View", exact=True)).to_have_value("diff")

    def fits(self, page):
        for selector in ("html", "#intent-review", ".intent-tools", ".intent-body"):
            self.assertTrue(page.locator(selector).evaluate("e => e.scrollWidth <= e.clientWidth + 1"), selector)

    def exercise(self, case, width, height):
        mobile = width < 600
        with sync_playwright() as pw:
            for engine in (pw.chromium, pw.webkit):
                program = os.environ.get("PLAYWRIGHT_WEBKIT_EXECUTABLE") if engine.name == "webkit" else None
                with self.subTest(engine=engine.name), engine.launch(executable_path=program) as browser:
                    page = browser.new_page(viewport={"width": width, "height": height},
                                            is_mobile=mobile, has_touch=mobile)
                    errors = []
                    page.on("pageerror", lambda error: errors.append(str(error)))
                    self.open_review(page)
                    self.fits(page)
                    case(page)
                    self.assertEqual(errors, [])


class StatementUI(BrowserCase):
    before = {"lib.rs": """pub(crate) fn launch() { run(); }

impl From {
    fn run() { if ready() { work(); } }
}
impl To {}
"""}
    source = """pub fn launch() { run(); }

impl From {}
impl To {
    fn run() { if ready() && open() { work(); } }
}
"""
    intent = '''step "Expose the entry point." {
    replace { pub(crate) } => { pub }
}
step "Move run." {
    in impl { From } { move fn run to impl { To } }
    in fn run { replace { ready() } => { ready() && open() } }
}
'''

    def statements(self, page):
        steps = page.locator(".intent-title")
        expect(steps).to_have_text(["Intent step 1 · Expose the entry point.", "Intent step 2 · Move run."])
        panels = page.locator("details.statement")
        expect(panels).to_have_count(3)
        expect(panels.first.locator(".line.del mark")).to_have_text("(crate)")
        expect(panels.nth(1)).to_contain_text("move fn run to impl { To }")
        expect(panels.last.locator(".line.add mark")).to_have_text("&& open()")
        panels.first.locator("summary").first.tap()
        expect(panels.first.locator(".source")).to_be_hidden()

        view = page.get_by_role("combobox", name="View", exact=True)
        view.select_option(label="Flow notes")
        expect(page.locator(".intent-tools [role=status]")).to_contain_text("1 with control changes")
        notes = panels.last.locator(".intent-control")
        expect(notes.locator(".add").first).to_contain_text("if ready() && open()")
        expect(notes.locator(".del").first).to_contain_text("if ready()")
        view.select_option(label="Source diff")
        expect(page.locator(".intent-control")).to_have_count(0)

        page.get_by_role("combobox", name="Filter diff", exact=True).select_option("1/2")
        expect(steps).to_have_text(["Intent step 2 · Move run."])
        expect(panels).to_have_count(2)
        self.fits(page)

    def test_read_the_diff_and_the_flow_notes_of_each_step(self):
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
        body = page.locator('[data-statement="1/1"]')
        expect(body.locator("summary").first).to_contain_text("3 places")
        places = body.locator(".source-place")
        expect(places).to_have_count(3)
        places.first.get_by_role("button", name="Next", exact=True).click()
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
        self.fits(page)

        page.get_by_role("combobox", name="Filter diff", exact=True).select_option("1/1")
        expect(second.locator("pre")).not_to_contain_text("setup();")
        second.get_by_role("button", name="Before", exact=True).click()
        expect(second.locator("pre")).not_to_contain_text("prepare();")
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
        panels = page.locator("details.statement")
        expect(panels).to_have_count(3)
        panel = panels.first
        expect(panel.locator("summary").first).to_contain_text("[1] [2] [3]")
        expect(panel.locator(".place-intents")).to_contain_text("replace { events() } => { preorder() }")
        place = panel.locator(".source-place")
        expect(place).to_have_count(1)
        expect(place).to_contain_text("fn process")
        expect(place.locator(".line.add mark")).to_have_text(["prepare", "preorder", "skip_subtree"])
        expect(place).to_contain_text("while let Some(event)")
        expect(place).not_to_contain_text("completed()")
        for width, height in [(320, 550), (1280, 800)]:
            page.set_viewport_size({"width": width, "height": height})
            self.fits(page)

    def test_join_the_edits_that_are_near_each_other(self):
        self.exercise(self.nearby, 375, 700)


if __name__ == "__main__":
    unittest.main()
