"""The base of the browser tests of the graph page: the browsers, the pages, and the places in them."""
import os
import re
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from playwright.sync_api import sync_playwright

from graph_page_fixture import GraphServer

DATA = os.environ.get("SEMILLA_GRAPH_DATA")
BIG = [folder for folder in os.environ.get("SEMILLA_GRAPH_BIG", "").split(":") if folder]
CHECKS = Path(__file__).with_name("graph_page_checks.js").read_text()
PHONE = {"viewport": {"width": 390, "height": 700}, "is_mobile": True, "has_touch": True}
SMALL_PHONE = {**PHONE, "viewport": {"width": 360, "height": 640}}
DESKTOP = {"viewport": {"width": 1280, "height": 800}}


class PageCase(unittest.TestCase):
    """One browser for all tests of a class, and one server for each test."""

    engine = "chromium"

    @classmethod
    def setUpClass(cls):
        if not DATA and not BIG:
            raise unittest.SkipTest("SEMILLA_GRAPH_DATA has no folder")
        playwright = sync_playwright().start()
        cls.addClassCleanup(playwright.stop)
        program = os.environ.get("PLAYWRIGHT_WEBKIT_EXECUTABLE") if cls.engine == "webkit" else None
        cls.browser = getattr(playwright, cls.engine).launch(executable_path=program)
        cls.addClassCleanup(cls.browser.close)

    def serve(self, data=DATA, **options):
        server = GraphServer(data, **options)
        self.addCleanup(server.__exit__)
        return server.__enter__()

    def new_page(self, screen=PHONE, **options):
        """A page that must have no error, no answer from another server, and no refused text."""
        context = self.browser.new_context(**{"reduced_motion": "reduce", **screen, **options})
        self.addCleanup(context.close)
        context.set_default_timeout(8000)
        page = context.new_page()
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.on("console", lambda message: "Policy" in message.text and errors.append(message.text))
        self.addCleanup(lambda: self.assertEqual(errors, []))
        return page

    def open(self, server, place="", screen=PHONE, **options):
        page = self.new_page(screen, **options)
        page.goto(server.url)
        page.locator(".tile").first.wait_for()
        if place:
            self.show(page, place)
        return page

    def leave(self, page, url):
        """Load a page again. WebKit gives an error for a request that did not end before that."""
        page.evaluate("SemillaGraph.project.loadNames()")
        page.goto("about:blank")
        page.goto(url)

    def member(self, page, name):
        number = page.evaluate("name => SemillaGraph.project.members.find(member => member.name === name).id", name)
        return f"m{number}"

    def item(self, page, name):
        number = page.evaluate("name => SemillaGraph.project.items.find(item => item.name === name).id", name)
        return f"n{number}"

    def show(self, page, name, kind="member"):
        """Open the card of a member or of an item."""
        place = getattr(self, kind)(page, name)
        page.evaluate("place => { location.hash = `#${SemillaGraph.review.step}/${place}`; }", place)
        self.card(page, place).wait_for()
        return place

    def card(self, page, place):
        return page.locator(f'.card[data-place="{place}"]')

    def name(self, page, text):
        """A name in the code of the open card."""
        return page.locator(".card .body .line a[data-go]").filter(has_text=re.compile(f"^{text}$")).first

    def scroll_top(self, page):
        return page.evaluate("document.querySelector('.card .body').scrollTop")

    def run_checks(self, page, check, chosen):
        page.evaluate(CHECKS)
        result = page.evaluate(f"GraphChecks.{check}({chosen})")
        self.assertEqual(result["problems"], [])
        self.assertGreater(result["count"], 5)


def in_webkit(case):
    return type(f"{case.__name__}InWebKit", (case,), {"engine": "webkit"})


class Together(unittest.TestSuite):
    """Run some suites at the same time. Each one has its own browser and its own result."""

    LISTS = ("failures", "errors", "skipped", "collectedDurations")

    def run(self, result, debug=False):
        with ThreadPoolExecutor() as pool:
            for part in pool.map(lambda suite: suite.run(unittest.TestResult()), self):
                result.testsRun += part.testsRun
                for name in self.LISTS:
                    getattr(result, name).extend(getattr(part, name))
        return result
