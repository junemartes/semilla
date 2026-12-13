"""Run after cargo build --release --locked -p semilla --bin semilla."""
import gzip
import json
import runpy
import subprocess
import tempfile
import threading
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener

browser = runpy.run_path(str(Path(__file__).with_name("intent-browser.py")))


class IntentBrowserTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        repo = root / "repo"
        repo.mkdir()

        def git(*args):
            return subprocess.check_output(
                ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                 "-c", "commit.gpgsign=false", *args], cwd=repo, text=True
            ).strip()

        git("init", "--quiet")
        git("commit", "--allow-empty", "-m", "Base")
        self.source = "struct Café; impl Café { fn run(&self) {} }\n"
        (repo / "lib.rs").write_text(self.source)
        git("add", "lib.rs")
        git("commit", "-m", "Add <Café>")
        self.intent = 'step "Introduce the type and its method." { add file "lib.rs" }\n'
        (root / "1.intent").write_text(self.intent)
        (root / "list.tsv").write_text(f"1\t.\t{git('rev-parse', 'HEAD^')}\t{git('rev-parse', 'HEAD')}\t1.intent\topen\n")
        rows = list(browser["rows"](root, repo / ".git", []))
        self.catalog = browser["Catalog"](browser["ROOT"] / "target/release/semilla", root / "cache", rows)
        self.addCleanup(self.catalog.workers.shutdown)
        server = browser["ThreadingHTTPServer"](("127.0.0.1", 0), browser["Handler"])
        server.catalog = self.catalog
        self.addCleanup(server.server_close)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        self.url = f"http://127.0.0.1:{server.server_port}"

    def get(self, path):
        req = Request(self.url + path, headers={"Accept-Encoding": "gzip"})
        with build_opener(ProxyHandler({})).open(req, timeout=10) as response:
            data = response.read()
            return gzip.decompress(data) if response.headers.get("Content-Encoding") == "gzip" else data

    def test_pinned_source_and_shared_report(self):
        self.assertEqual(json.loads(self.get("/catalog.json"))[0][:4], ["1", "Semilla #1", "Add <Café>", 1])
        self.assertEqual(self.get("/raw/1").decode(), self.intent)
        entry = self.catalog.entries["1"]
        self.assertFalse(self.catalog.report(entry).exists())
        with ThreadPoolExecutor(max_workers=2) as pool:
            list(pool.map(self.get, ["/intent/1", "/intent/1"]))
        self.catalog.workers.shutdown()
        self.assertEqual(self.get("/status/1"), b"ready")
        page = self.get("/intent/1")
        self.assertIn(b'id="intent-data"', page)
        self.assertIn("Add &lt;Café&gt;", page.decode())
        self.assertEqual(page, self.get("/intent/1"))
        syntax = json.loads(self.get("/syntax/1/new?file=lib.rs"))
        self.assertEqual(syntax["text"], self.source)
        self.assertIn("IMPL", [node["kind"] for node in syntax["nodes"]])
        for path in ["/raw/unknown", "/syntax/1/HEAD?file=lib.rs", "/syntax/1/new?file=../lib.rs"]:
            with self.assertRaises(HTTPError) as error:
                self.get(path)
            self.assertEqual(error.exception.code, 404)


if __name__ == "__main__":
    unittest.main()
