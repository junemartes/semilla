"""Serve a real review of two temporary Git revisions on a private loopback port."""
import os
import runpy
import subprocess
import tempfile
import threading
import unittest
from pathlib import Path

browser = runpy.run_path(str(Path(__file__).with_name("intent-browser.py")))


class IntentLibrary(unittest.TestCase):
    before = {}
    extra = {}
    source = "struct Café; impl Café { fn run(&self) {} }\n"
    intent = 'step "Introduce the type and its method." { add file "lib.rs" }\n'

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
        def write(files):
            for filename, text in files.items():
                target = repo / filename
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(text)
                git("add", filename)

        write(self.before)
        git("commit", "--allow-empty", "-m", "Base")
        write({"lib.rs": self.source, **self.extra})
        git("commit", "-m", "Add <Café>")
        (root / "1.intent").write_text(self.intent)
        (root / "list.tsv").write_text(f"1\t.\t{git('rev-parse', 'HEAD^')}\t{git('rev-parse', 'HEAD')}\t1.intent\topen\n")
        rows = list(browser["rows"](root, repo / ".git", []))
        binary = Path(os.environ.get("SEMILLA_BIN", browser["ROOT"] / "target/release/semilla"))
        self.catalog = browser["Catalog"](binary.resolve(), root / "cache", rows)
        self.addCleanup(self.catalog.workers.shutdown)
        if self.catalog.symbols:
            self.addCleanup(self.catalog.symbols.stop)
        server = browser["ThreadingHTTPServer"](("127.0.0.1", 0), browser["Handler"])
        server.catalog = self.catalog
        self.addCleanup(server.server_close)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        self.url = f"http://127.0.0.1:{server.server_port}"
