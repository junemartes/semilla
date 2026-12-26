"""Exercise the graph page in real browsers.

SEMILLA_GRAPH_DATA is the folder with the data of the project in `graph_page_fixture/`.
PLAYWRIGHT_WEBKIT_EXECUTABLE is another WebKit program, for a computer that needs one.
SEMILLA_GRAPH_BIG has folders with the data of real changes, with `:` between them. The tests of
`BigData` run only with this variable, because they open some thousand cards.
"""
import re
import tempfile
import unittest
from pathlib import Path

from playwright.sync_api import expect

from graph_page_case import BIG, CHECKS, DATA, DESKTOP, SMALL_PHONE, PageCase, Together, in_webkit
from graph_page_fixture import ASSETS, offline_page

OWN = "member => !member.isLibrary"


def units(text, part):
    """The position of a part of a text, in UTF-16 units."""
    return len(text[:text.index(part)].encode("utf-16-le")) // 2


class Content(PageCase):
    """The cards show the full text of the project and each change."""

    def test_each_card_of_the_project_is_complete(self):
        self.run_checks(self.open(self.serve(), screen=SMALL_PHONE), "checkMembers", OWN)

    def test_each_card_of_an_item_opens(self):
        self.run_checks(self.open(self.serve(), screen=SMALL_PHONE), "checkItems", "item => !item.isLibrary")

    def test_cards_of_the_library_open(self):
        chosen = "member => member.isLibrary && member.id % 9 === 0"
        self.run_checks(self.open(self.serve()), "checkMembers", chosen)

    def test_the_full_file_has_line_numbers(self):
        page = self.open(self.serve(), "urgency")
        page.locator(".views a", has_text="File").click()
        rows = page.locator(".file .line")
        expect(rows.filter(has_text="pub fn urgency")).to_be_in_viewport()
        numbers = [number for number in rows.evaluate_all("rows => rows.map(row => row.dataset.line)") if number]
        self.assertEqual(numbers, [str(number + 1) for number in range(len(numbers))])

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
        page = self.open(self.serve())
        page.evaluate(CHECKS)
        for rows, how, selector, expected in cases:
            with self.subTest(rows=rows, selector=selector):
                found = page.evaluate("row => GraphChecks.textsOf(...row)", [rows, how, selector])
                self.assertEqual(found, expected)

    def test_the_text_of_the_project_is_not_html(self):
        server = self.serve()
        server.state["title"] = "<img src=x> title"
        server.add_step(2)
        server.state["steps"][1]["title"] = "<img src=x> step"
        page = self.open(server)
        expect(page.get_by_placeholder("Search in <img src=x> title")).to_be_visible()
        page.get_by_role("button", name="Step 1 of 2").tap()
        expect(page.locator("#menu .step", has_text="<img src=x> step")).to_be_visible()
        page.keyboard.press("Escape")
        self.show(page, "lib.rs", "item")
        page.locator(".views a", has_text="File").click()
        expect(page.locator(".file .line", has_text="Water the <plants>")).to_have_count(1)
        self.assertEqual(page.locator("img,plants").count(), 0)


class Names(PageCase):
    """The names, the comments, and the moves in the code."""

    def test_a_name_shows_its_type_and_opens_its_definition(self):
        page = self.open(self.serve())
        start = self.show(page, "next")
        self.name(page, "urgency").tap()
        code = page.locator("#dock .name code")
        expect(code).to_contain_text("fn urgency(&self, today: u32) -> u32")
        expect(page.locator(".card .current-name")).to_have_text("urgency")
        self.name(page, "urgency").tap()
        expect(self.card(page, self.member(page, "urgency"))).to_be_visible()
        expect(code).to_contain_text("fn urgency")
        page.go_back()
        expect(self.card(page, start)).to_be_visible()
        expect(page.locator(".card .current-name")).to_have_text("urgency")

    def test_the_arrows_of_the_bar_go_through_the_uses_of_a_variable(self):
        page = self.open(self.serve(), "wrap")
        page.locator(".card .body .line a[v]", has_text=re.compile("^line$")).first.tap()
        middle = page.locator("#dock .bar .middle")
        expect(middle).to_contain_text("1 of ")
        expect(page.locator("#dock .name code")).to_contain_text("line: &mut String")
        page.get_by_role("button", name="Next use").tap()
        expect(middle).to_contain_text("2 of ")
        page.get_by_role("button", name="Close", exact=True).tap()
        expect(page.locator(".same-name")).to_have_count(0)
        expect(page.locator("#dock .name")).to_have_count(0)

    def test_a_short_name_shows_its_full_path(self):
        page = self.open(self.serve(), "set_mark")
        expect(page.locator(".card .body")).not_to_contain_text("Self::BEST")
        self.name(page, "BEST").tap()
        expect(page.locator("#dock .name")).to_contain_text("Self::BEST")

    def test_the_users_of_a_name_open(self):
        page = self.open(self.serve(), "urgency")
        page.locator(".card h2 a[data-go]").tap()
        page.get_by_role("button", name="Uses 2").tap()
        panel = page.locator("#panel [role=dialog]")
        expect(panel.locator(".member")).to_have_count(2)
        panel.locator(".member", has_text="fn next").tap()
        expect(self.card(page, self.member(page, "next"))).to_be_visible()
        expect(page.locator(".card .current-name")).to_have_text("urgency")

    def test_each_comment_opens_in_the_screen(self):
        page = self.open(self.serve(), screen=SMALL_PHONE)
        bubble = page.locator("#bubble")
        for name in ("urgency", "add", "wrap"):
            self.show(page, name)
            notes = page.locator(".card .note-button")
            self.assertGreater(notes.count(), 0)
            for note in notes.all():
                note.click()
                expect(bubble).to_be_visible()
                self.assertTrue(bubble.inner_text().strip())
                box = bubble.bounding_box()
                self.assertGreaterEqual(box["x"], 0)
                self.assertGreaterEqual(box["y"], 0)
                self.assertLessEqual(box["x"] + box["width"], 360)
                self.assertLessEqual(box["y"] + box["height"], 640)
                note.click()
                expect(bubble).to_be_hidden()

    def test_a_comment_shows_its_markdown(self):
        page = self.open(self.serve(), "summary")
        page.locator(".card h2 .note-button").tap()
        bubble = page.locator("#bubble")
        expect(bubble.locator(".md-bold")).to_have_text("next")
        expect(bubble.locator(".list-item")).to_have_count(2)
        expect(bubble.locator("a")).to_have_attribute("href", "https://example.com/guide")
        self.show(page, "Note", "item")
        page.locator(".card h2 .note-button").tap()
        expect(bubble.locator(".table-block .cell")).to_have_text(["mark", "word", "0", "new", "5", "best"])

    def test_all_comments_open_and_stay_open(self):
        page = self.open(self.serve(), "wrap")
        expect(page.locator(".card .prose")).to_have_count(0)
        page.get_by_role("button", name="Show all comments").tap()
        expect(page.locator(".card .prose", has_text="A word that is longer")).to_be_visible()
        self.leave(page, page.url)
        expect(page.locator(".card .prose", has_text="A word that is longer")).to_be_visible()

    def test_a_move_shows_its_two_places(self):
        page = self.open(self.serve())
        parse = self.show(page, "parse")
        page.locator(".card .move-link", has_text="moved to").tap()
        panel = page.locator("#panel [role=dialog]")
        expect(panel.locator("header")).to_contain_text("text.rs, line")
        expect(panel.locator(".panel-body")).to_contain_text("fn split_day")
        panel.get_by_role("button", name="Open the new place").tap()
        expect(self.card(page, self.member(page, "split_day"))).to_be_visible()
        page.locator(".card .move-link", has_text="moved from").tap()
        expect(panel).to_be_visible()
        page.keyboard.press("Escape")
        expect(panel).to_be_hidden()
        page.go_back()
        expect(self.card(page, parse)).to_be_visible()


class Way(PageCase):
    """The way through the change: the map, the steps, the marks, and the search."""

    def test_the_buttons_go_through_each_place(self):
        page = self.open(self.serve())
        route = page.evaluate("SemillaGraph.project.route.map(place => `m${place.member}`)")
        page.get_by_role("button", name="Start").tap()
        for k, place in enumerate(route):
            expect(self.card(page, place)).to_be_visible()
            expect(page.locator("#dock .middle")).to_contain_text(f"{k + 1} of {len(route)}")
            if k + 1 < len(route):
                page.evaluate("SemillaGraph.route.toPlace(SemillaGraph.state.place + 1)")
        page.get_by_role("button", name="Map").tap()
        expect(page.locator(".card")).to_have_count(0)

    def test_the_marks_stay_and_belong_to_the_change(self):
        server = self.serve()
        page = self.open(server)
        first = page.evaluate("SemillaGraph.project.route[0].member")
        page.get_by_role("button", name="Start").tap()
        page.get_by_role("button", name="Seen, next").tap()
        expect(self.card(page, f"m{first}")).to_have_count(0)
        self.assertNotIn(f'"{first}"', page.evaluate("Object.values(localStorage).join()"))
        self.leave(page, server.url)
        progress = page.locator(".progress")
        expect(progress).not_to_contain_text("0%")
        page.get_by_role("button", name="Continue").tap()
        expect(page.locator(".card")).to_be_visible()
        expect(self.card(page, f"m{first}")).to_have_count(0)
        server.state["key"] = "another change"
        self.leave(page, f"{server.url}?again")
        expect(progress).to_have_text("0%")
        expect(page.get_by_role("button", name="Start")).to_be_visible()

    def test_the_lines_of_the_map_end_at_their_items(self):
        for screen in (SMALL_PHONE, DESKTOP):
            self.run_checks(self.open(self.serve(), screen=screen), "checkMap", "")

    def test_the_way_ends_when_each_change_is_read(self):
        page = self.open(self.serve())
        page.get_by_role("button", name="Start").tap()
        page.locator(".card").wait_for()
        page.evaluate("""async () => {
            while (SemillaGraph.state.at) {
                SemillaGraph.route.finish();
                await new Promise(done => setTimeout(done, 30));
            }
        }""")
        expect(page.locator(".progress")).to_have_text("100%")
        self.assertEqual(page.evaluate("""SemillaGraph.project.members
            .filter(member => member.changed && !SemillaGraph.marks.has(member)).map(member => member.name)"""), [])

    def test_the_menu_opens_a_step(self):
        page = self.open(self.serve())
        page.get_by_role("button", name=re.compile("^Progress and steps")).tap()
        steps = page.locator("#menu .step")
        self.assertEqual(steps.count(), page.evaluate("SemillaGraph.project.steps.length"))
        steps.nth(1).tap()
        expect(page.locator("#menu")).to_be_hidden()
        expect(page.locator("#dock .step-text")).to_contain_text("Give each note a list of tags")

    def test_the_search_finds_items_and_functions(self):
        page = self.open(self.serve())
        page.get_by_role("textbox").fill("shelf")
        expect(page.locator("#results a").first).to_contain_text("Shelf")
        page.get_by_role("textbox").fill("fn twins")
        page.locator("#results a").first.tap()
        expect(self.card(page, self.member(page, "twins"))).to_be_visible()
        page.get_by_role("textbox").fill("nothing has this name")
        expect(page.locator("#results")).to_contain_text("No type or method has this name.")

    def test_the_neighbours_open(self):
        page = self.open(self.serve(), "split_day")
        above = page.locator(".neighbours.up .neighbour", has_text="parse")
        expect(above).to_contain_text("new call")
        page.mouse.move(195, 560)
        page.mouse.down()
        page.mouse.move(195, 680, steps=4)
        page.mouse.up()
        above.tap()
        expect(self.card(page, self.member(page, "parse"))).to_be_visible()

    def test_two_steps_have_a_switch(self):
        server = self.serve()
        server.add_step(2)
        page = self.open(server)
        expect(page.locator("#menu")).to_be_hidden()
        page.get_by_role("button", name="Step 1 of 2 of the change set").tap()
        page.locator("#menu .step", has_text="Step 2 of the test").tap()
        expect(page.get_by_role("button", name="Step 2 of 2 of the change set")).to_be_visible()
        self.assertTrue(page.url.endswith("#2/map"))
        self.assertIn("graph/full/2/index.json", server.requests)
        place = self.show(page, "twins")
        self.assertTrue(page.url.endswith(f"#2/{place}"))
        self.leave(page, page.url)
        expect(self.card(page, place)).to_be_visible()
        expect(page.get_by_role("button", name="Step 2 of 2 of the change set")).to_be_visible()

    def test_one_step_has_no_switch(self):
        page = self.open(self.serve())
        expect(page.locator("#top [data-act=switch]")).to_have_count(0)


class Requests(PageCase):
    """The data: the facts that come later, the failures, and the offline report."""

    def test_the_facts_come_later(self):
        server = self.serve(facts="working")
        page = self.new_page()
        page.clock.install()
        page.goto(server.url)
        loading = page.get_by_text("Names and types are loading.")
        expect(loading).to_be_visible()
        place = self.show(page, "parse")
        called = page.locator(".neighbours.down .neighbour")
        expect(called).to_have_count(1)
        page.evaluate("document.querySelector('.card .body').scrollTop = 120")
        top = page.locator(".card").bounding_box()["y"]
        self.assertFalse([name for name in server.requests if name.startswith("graph/full/")])
        page.clock.run_for(3500)
        expect(loading).to_be_visible()
        server.finish()
        page.clock.run_for(3500)
        expect(loading).to_have_count(0)
        expect(called).to_have_count(4)
        expect(self.card(page, place)).to_be_visible()
        self.assertEqual(self.scroll_top(page), 120)
        self.assertAlmostEqual(page.locator(".card").bounding_box()["y"], top, delta=1)
        server.requests.clear()
        page.clock.run_for(9000)
        self.show(page, "trim")
        self.assertNotIn("graph/state.json", server.requests)
        self.assertFalse([name for name in server.requests if name.startswith("graph/first/")])

    def test_a_change_with_no_facts_has_a_note_in_the_menu(self):
        server = self.serve(facts="none")
        server.state["note"] = "The project has no <Cargo.toml>."
        page = self.open(server, "parse")
        note = page.get_by_text("The project has no <Cargo.toml>.")
        expect(note).to_have_count(0)
        expect(page.get_by_text("Names and types are loading.")).to_have_count(0)
        page.get_by_role("button", name=re.compile("^Progress and steps")).tap()
        expect(note).to_be_visible()

    def test_the_menu_has_the_links_of_the_server(self):
        server = self.serve()
        server.state["links"] = [
            {"label": "Statements", "href": "report/"},
            {"label": "List", "href": "/list"},
            {"label": "Other server", "href": "//example.com/"},
            {"label": "Other page", "href": "https://example.com/"},
            {"label": "Script", "href": "javascript:alert(1)"},
        ]
        page = self.open(server)
        page.get_by_role("button", name=re.compile("^Progress and steps")).tap()
        links = page.locator("#menu .menu-links a")
        expect(links).to_have_text(["Statements", "List"])
        links.first.tap()
        page.wait_for_url(f"{server.url}report/")

    def test_a_failed_start_can_run_again(self):
        server = self.serve()
        server.failing = {"index.json"}
        page = self.new_page()
        page.goto(server.url)
        expect(page.get_by_role("alert")).to_be_visible()
        server.failing = set()
        page.get_by_role("button", name="Try again").tap()
        expect(page.locator(".tile").first).to_be_visible()
        expect(page.get_by_role("alert")).to_be_hidden()

    def test_a_failed_card_can_run_again(self):
        server = self.serve()
        page = self.open(server, "next")
        file = page.evaluate("SemillaGraph.project.members.find(member => member.name === 'trim').file.id")
        page.evaluate("SemillaGraph.project.texts.clear()")
        server.failing = {f"f{file}.json"}
        trim = self.member(page, "trim")
        page.evaluate("place => { location.hash = `#1/${place}`; }", trim)
        expect(page.get_by_role("alert")).to_have_text("The text of this item did not load.")
        server.failing = set()
        page.get_by_role("button", name="Try again").tap()
        expect(self.card(page, trim)).to_be_visible()

    def test_the_offline_report_is_one_file(self):
        state = {"title": "Notes", "key": "offline", "steps": [{"step": 1, "title": "One"}], "facts": "ready",
                 "note": None}
        with tempfile.TemporaryDirectory() as folder:
            report = Path(folder) / "report.html"
            report.write_text(offline_page(DATA, state))
            page = self.new_page()
            requests = []
            page.on("request", lambda request: requests.append(request.url))
            page.goto(report.as_uri())
            expect(page.locator(".tile").first).to_be_visible()
            self.show(page, "trim")
            self.name(page, "Some").tap()
            expect(page.locator("#dock .name code")).to_contain_text("Some")
            self.assertEqual({url.split("#")[0] for url in requests}, {report.as_uri()})


class Controls(PageCase):
    """The mouse, the keyboard, and the names of the buttons."""

    def test_the_mouse_moves_the_map_and_the_text(self):
        page = self.open(self.serve(), screen=DESKTOP)
        tile = page.locator(".tile").first
        before = tile.bounding_box()
        page.mouse.move(640, 600)
        page.mouse.down()
        page.mouse.move(600, 520, steps=4)
        page.mouse.up()
        after = tile.bounding_box()
        self.assertAlmostEqual(after["x"], before["x"] - 40, delta=1)
        self.assertAlmostEqual(after["y"], before["y"] - 80, delta=1)
        self.show(page, "parse")
        box = page.locator(".card .body").bounding_box()
        card = page.locator(".card").bounding_box()
        top = self.scroll_top(page)
        page.mouse.move(box["x"] + 100, box["y"] + 100)
        page.mouse.wheel(0, 90)
        expect(page.locator(".edge.top")).to_contain_text("↑")
        self.assertGreater(self.scroll_top(page), top)
        self.assertEqual(page.locator(".card").bounding_box()["y"], card["y"])

    def test_the_keyboard_reaches_each_place(self):
        page = self.open(self.serve(), screen=DESKTOP)
        page.locator("#search").focus()
        page.locator(".tile").first.focus()
        page.keyboard.press("Enter")
        expect(page.locator(".card")).to_be_focused()
        page.keyboard.press("Tab")
        self.assertTrue(page.evaluate("document.activeElement.closest('.card') !== null"))
        page.keyboard.press("Escape")
        expect(page.locator(".card")).to_have_count(0)
        page.keyboard.press("ArrowRight")
        expect(page.locator(".card")).to_be_visible()
        self.assertRegex(page.url, r"#1/m\d+$")
        page.locator("#search").fill("twins")
        page.keyboard.press("ArrowDown")
        expect(page.locator("#results a").first).to_be_focused()
        page.keyboard.press("Enter")
        twins = self.card(page, self.member(page, "twins"))
        expect(twins).to_be_visible()
        top = self.scroll_top(page)
        twins.focus()
        page.keyboard.press("ArrowDown")
        self.assertGreater(self.scroll_top(page), top)

    def test_a_dialog_keeps_the_focus_and_gives_it_back(self):
        page = self.open(self.serve(), screen=DESKTOP)
        button = page.get_by_role("button", name=re.compile("^Progress and steps"))
        button.focus()
        page.keyboard.press("Enter")
        dialog = page.locator("#menu [role=dialog]")
        expect(dialog).to_be_focused()
        page.keyboard.press("Tab")
        self.assertTrue(page.evaluate("document.activeElement.closest('#menu') !== null"))
        page.keyboard.press("Escape")
        expect(dialog).to_be_hidden()
        expect(button).to_be_focused()

    def test_each_button_has_a_name(self):
        page = self.open(self.serve())
        nameless = """() => [...document.querySelectorAll('[role=button],button,input')]
            .filter(element => element.offsetParent && !element.matches('[aria-hidden=true]'))
            .filter(element => !(element.getAttribute('aria-label') || element.textContent).trim())
            .map(element => element.outerHTML)"""
        self.assertEqual(page.evaluate(nameless), [])
        for name in ("parse", "wrap", "split_day"):
            self.show(page, name)
            self.assertEqual(page.evaluate(nameless), [])
        page.locator(".card .move-link").tap()
        self.assertEqual(page.evaluate(nameless), [])

    def test_the_full_screen_stays_on_the_route(self):
        page = self.open(self.serve(), "split_day")
        place = page.evaluate("SemillaGraph.state.place")
        page.get_by_role("button", name="Full screen").tap()
        expect(page.locator("#top")).to_be_hidden()
        page.keyboard.press("ArrowRight")
        expect(page.locator("#dock .middle")).to_contain_text(f"{place + 2} of ")
        self.assertTrue(page.url.endswith("/full"))
        page.keyboard.press("Escape")
        expect(page.locator("#top")).to_be_visible()

    def test_reduced_motion_has_no_animation(self):
        server = self.serve()
        moving = """document.getAnimations().flatMap(({ effect }) => effect.getKeyframes())
            .filter(key => key.transform).length"""
        for preference, moves in (("reduce", False), ("no-preference", True)):
            page = self.open(server, reduced_motion=preference)
            page.get_by_role("button", name="Start").tap()
            expect(page.locator(".card")).to_have_count(1)
            self.assertEqual(page.evaluate(moving) > 0, moves)

    def test_dark_and_light_have_readable_text(self):
        server = self.serve()
        colors = "[document.body, document.querySelector('.tile b')].map(element => getComputedStyle(element))" \
                 ".flatMap(style => [style.backgroundColor, style.color])"
        light = self.open(server, color_scheme="light").evaluate(colors)
        dark = self.open(server, color_scheme="dark").evaluate(colors)
        self.assertEqual([light[0], light[1]], ["rgb(243, 243, 246)", "rgb(21, 22, 28)"])
        self.assertEqual([dark[0], dark[1]], ["rgb(15, 16, 20)", "rgb(236, 238, 244)"])


class Files(unittest.TestCase):
    """The files of the page."""

    def test_a_file_can_go_into_the_offline_report(self):
        for path in ASSETS.iterdir():
            text = path.read_text()
            if path.suffix != ".html":
                self.assertNotRegex(text, r"<!--|</script|</style", path.name)
            self.assertNotRegex(text, r"(src|href)=\"(https?:|//|/)", path.name)

    def test_the_page_names_each_file(self):
        page = (ASSETS / "index.html").read_text()
        named = set(re.findall(r'(?:src|href)="([^"]+)"', page))
        self.assertEqual(named, {path.name for path in ASSETS.iterdir()} - {"index.html"})


class BigData(PageCase):
    """The checks that hold for the data of each change."""

    def each(self, check, chosen):
        for folder in BIG:
            with self.subTest(folder=folder):
                page = self.open(self.serve(folder))
                page.set_default_timeout(0)
                self.run_checks(page, check, chosen)

    def test_the_cards_are_complete(self):
        self.each("checkMembers", "member => member.changed || member.id % 20 === 0")

    def test_the_lines_of_the_map_end_at_their_items(self):
        self.each("checkMap", "")

    def test_each_item_opens(self):
        self.each("checkItems", "() => true")


CASES = [Content, Names, Way, Requests, Controls]


def load_tests(loader, tests, pattern):
    def suite(cases):
        return unittest.TestSuite(map(loader.loadTestsFromTestCase, cases))

    parts = [suite([Files])]
    if DATA or not BIG:
        parts += [suite(CASES), suite(map(in_webkit, CASES))]
    if BIG:
        parts.append(suite([BigData]))
    return Together(parts)


if __name__ == "__main__":
    unittest.main()
