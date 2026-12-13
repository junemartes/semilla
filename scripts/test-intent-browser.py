"""Run after cargo build --release --locked -p semilla --bin semilla."""
import gzip
import json
import os
import unittest
from concurrent.futures import ThreadPoolExecutor
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener

from intent_browser_fixture import IntentLibrary


class IntentBrowserTest(IntentLibrary):
    def get(self, path):
        req = Request(self.url + path, headers={"Accept-Encoding": "gzip"})
        with build_opener(ProxyHandler({})).open(req, timeout=10) as response:
            data = response.read()
            return gzip.decompress(data) if response.headers.get("Content-Encoding") == "gzip" else data

    @unittest.skipUnless(os.environ.get("SEMILLA_RUST_ANALYZER"), "Requires rust-analyzer")
    def test_pinned_symbol_locations(self):
        name = self.source.encode().index(b"run")
        query = "/symbols/1/new?file=lib.rs&offset=" + str(name)
        location = json.loads(self.get(query))["definitions"][0]
        self.assertEqual(location["file"], "lib.rs")
        self.assertEqual(location["column"], self.source.index("run") + 1)
        for path in [query.replace("/new", "/HEAD"), query.replace("lib.rs", "../lib.rs")]:
            with self.assertRaises(HTTPError) as error:
                self.get(path)
            self.assertEqual(error.exception.code, 404)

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
