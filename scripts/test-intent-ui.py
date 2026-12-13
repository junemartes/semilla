"""Exercise the hosted library and the embedded review in real browsers."""
import unittest

from playwright.sync_api import expect, sync_playwright

from intent_browser_fixture import IntentLibrary


class ReviewUI(IntentLibrary):
    source = """pub struct Café { name: String, open: bool, tables: usize }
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
        page.locator("article a").first.click()
        expect(page.locator(".pf-step")).to_be_visible(timeout=20000)
        expect(page.get_by_role("combobox", name="Group by", exact=True)).to_have_value("statements")

    def fits(self, page):
        # The document and review can both scroll independently of a graph.
        for selector in ("html", "#intent-review", ".intent-tools", ".method-graphs"):
            self.assertTrue(page.locator(selector).evaluate("e => e.scrollWidth <= e.clientWidth + 1"), selector)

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
            self.fits(page)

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
        page.get_by_role("button", name="Expand method").tap()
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
        before = graph.bounding_box()["width"]
        section.get_by_role("button", name="Zoom in").click()
        zoomed = graph.bounding_box()["width"]
        self.assertGreater(zoomed, before)
        page.set_viewport_size({"width": 375, "height": 650})
        expect(section).to_have_css("width", "375px")
        self.assertAlmostEqual(graph.bounding_box()["width"], zoomed, delta=1)
        section.get_by_role("button", name="Next changed node").click()
        expect(section.locator(".mf-node.selected")).to_be_in_viewport()
        section.get_by_role("button", name="Restore method size").click()
        page.locator(".pf-method > summary").click()
        expect(page.locator(".mf-canvas")).to_have_count(0)
        page.locator(".pf-files").get_by_role("button", name="Source diff").click()
        back = page.get_by_role("button", name="Back to graph")
        expect(back).to_be_in_viewport()
        code = page.locator(".statement .source")
        expect(code).to_be_visible()
        self.assertTrue(code.evaluate("e => e.scrollWidth <= e.clientWidth + 1"))
        back.click()
        expect(page.locator(".pf-files")).to_be_in_viewport()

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

    def test_rotate_expanded_method_and_read_source(self):
        self.exercise(self.method, 390, 720)

    def test_resize_structure_with_syntax_open(self):
        self.exercise(self.structure, 1280, 800)

    def test_follow_method_from_file_to_declaration_on_phone(self):
        self.exercise(self.file_view, 320, 550)


if __name__ == "__main__":
    unittest.main()
