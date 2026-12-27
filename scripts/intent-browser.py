#!/usr/bin/env python3
"""Read-only browser for Semilla's two pinned intent catalogs. No checkouts or builds."""
import argparse
import gzip
import hashlib
import html
import ipaddress
import json
import os
import re
import subprocess
import threading
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from intent_shelf import Shelf
from intent_symbols import Symbols
from symbol_projects import LANGUAGES

ROOT = Path(__file__).resolve().parents[1]
TABLES = ROOT / "crates/semilla-transform/tests"
INDEX = Path(__file__).with_name("intent-browser.html")
# The files with a syntax tree.
PARSED = tuple(suffix for language in LANGUAGES for suffix in language.languages)
GRAPH_TYPES = {".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".json": "application/json"}
GRAPH_POLICY = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'"
REPORT_POLICY = GRAPH_POLICY.replace("script-src 'self'", "script-src 'unsafe-inline'")
BROWSER = b"<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>"


@dataclass(frozen=True)
class Review:
    key: str
    repo: Path
    old: str
    new: str
    intent: Path
    label: str
    title: str
    steps: int
    digest: str

    def git(self, *args):
        return ["git", "--git-dir", str(self.repo), *args]

    def tree(self, root, revision):
        path = root / revision
        path.mkdir()
        with subprocess.Popen(self.git("archive", revision), stdout=subprocess.PIPE) as archive:
            subprocess.run(["tar", "-xf", "-", "-C", path], stdin=archive.stdout, check=True, timeout=180)
            if archive.wait(timeout=30):
                raise ValueError("The pinned revision is missing")
        return path

    def syntax(self, side, file, binary):
        if side not in ("old", "new") or not file.lower().endswith(PARSED) or any(p in ("", ".", "..") for p in file.split("/")):
            raise ValueError("Unknown source")
        rev = self.old if side == "old" else self.new
        source = subprocess.check_output(self.git("cat-file", "blob", rev + ":" + file), timeout=15)
        nodes = subprocess.check_output([binary, "intent", "syntax", "--file=" + file], input=source, timeout=60)
        return b'{"text":' + json.dumps(source.decode()).encode() + b',"nodes":' + nodes + b"}"

    def nav(self, neighbours=()):
        links = "".join(
            '<a href="/intent/' + entry.key + '" title="' + html.escape(entry.label) + '">' + label + "</a>"
            for entry, label in neighbours if entry
        )
        return (
            '<nav class="ib-nav"><a href="/">← All intents</a><strong>' + html.escape(self.label) +
            '</strong>' + links + '<a href="/raw/' + self.key + '" target="_blank" rel="noopener">Intent file ↗</a></nav>'
        )


def rows(folder, git_dir, repos):
    for line in (folder / "list.tsv").read_text().splitlines():
        if line.startswith("#") or not line:
            continue
        key, repo, old, new, name, *_ = line.split("\t")
        if not re.fullmatch(r"[a-zA-Z0-9._-]+", key) or not all(re.fullmatch(r"[0-9a-f]{40}", x) for x in (old, new)):
            raise ValueError("Invalid catalog row " + key)
        intent = (folder / name).resolve()
        if not intent.is_relative_to(folder.resolve()) or intent.suffix != ".intent":
            raise ValueError("Unexpected intent path")
        raw = intent.read_text()
        steps = re.findall(r'(?m)^step\s+"((?:[^"\\]|\\.)*)"', raw)
        title = " ".join(steps[0].replace('\\"', '"').split()) if steps else intent.stem
        if repo == ".":
            path = git_dir
            label = "Semilla"
            message = subprocess.check_output(["git", "--git-dir", str(path), "log", "-1", "--format=%B", new], text=True)
            title = next((s.strip() for s in message.splitlines() if s.strip() and not s.startswith("Merge ")), title)
        else:
            label = Path(repo).stem.replace("--", "/")
            path = next((r / Path(repo).name for r in repos if (r / Path(repo).name).is_dir()), folder / repo)
        digest = hashlib.sha256((key + old + new + raw).encode()).hexdigest()
        yield Review(key, path, old, new, intent, label + " #" + intent.stem, title, len(steps), digest)


class Catalog:
    def __init__(self, binary, cache, entries):
        self.binary = binary
        self.symbols = Symbols()
        cache.mkdir(parents=True, exist_ok=True)
        with binary.open("rb") as program:
            revision = hashlib.file_digest(program, "sha256")
        revision.update(Path(__file__).read_bytes())
        revision.update(" ".join(self.symbols.programs).encode())
        revision.update(json.dumps([(e.key, e.title) for e in entries]).encode())
        prefix = revision.hexdigest()[:16]
        self.analyzer = cache / "analyzer"
        self.entries = {e.key: e for e in entries}
        self.neighbours = {
            entry.key: [(entries[i - 1] if i else None, "Previous"), (entries[i + 1] if i + 1 < len(entries) else None, "Next")]
            for i, entry in enumerate(entries)
        }
        # rust-analyzer needs much memory, so only one review at a time gets its names.
        self.reports = Shelf(cache, prefix, ".html.gz", 2, self.make_report)
        self.pages = Shelf(cache, prefix, ".page", 2, self.make_page)
        self.names = Shelf(cache, prefix, ".names", 1, self.make_names)
        self.syntax_slots = threading.BoundedSemaphore(2)
        self.manifest = gzip.compress(json.dumps([
            [e.key, e.label, e.title, e.steps, e.old[:9], e.new[:9]] for e in entries
        ]).encode())

    def stop(self):
        for shelf in (self.reports, self.pages, self.names):
            shelf.workers.shutdown()

    def review(self, entry, root, *options):
        command = [self.binary, "intent", "review", *options,
                   entry.tree(root, entry.old), entry.tree(root, entry.new), entry.intent]
        subprocess.run(command, timeout=900, check=True, stdout=subprocess.DEVNULL)

    def make_page(self, entry, root):
        self.review(entry, root, "--no-analyzer", "--graph-folder", root / "page")
        return root / "page"

    def make_names(self, entry, root):
        self.review(entry, root, "--analyzer-folder", self.analyzer, "--graph-folder", root / "page")
        return root / "page"

    def make_report(self, entry, root):
        report = root / "report.html"
        self.review(entry, root, "--flow", "--full", "--html", report)
        title = html.escape(entry.label + " · " + entry.title)
        symbols = ' data-symbols="' + " ".join(self.symbols.programs) + '"' if self.symbols.programs else ""
        page = report.read_text().replace("<body>", '<body' + symbols + ' data-intent-key="' + entry.key + '">', 1)
        page = page.replace("<h1>Intent review</h1>", entry.nav(self.neighbours[entry.key]) + "<h1>" + html.escape(entry.title) + "</h1>", 1)
        page = page.replace("<title>Semilla · Intent review</title>", "<title>" + title + "</title>", 1)
        compressed = root / "result.gz"
        compressed.write_bytes(gzip.compress(page.encode(), compresslevel=4))
        return compressed

    def graph_state(self, entry):
        """The state of the graph page: the page opens first, and its names come later."""
        progress = self.names.state(entry)
        shelf = self.names if progress == "ready" else self.pages
        state = json.loads((shelf.path(entry) / "graph/state.json").read_text())
        if progress == "error":
            state["note"] = "The names and the types are not available: rust-analyzer did not complete."
        elif progress != "ready":
            state["facts"] = "working"
        links = [{"label": label, "href": "/intent/" + near.key + "/"} for near, label in self.neighbours[entry.key] if near]
        return state | {
            "title": entry.label + " · " + entry.title,
            "links": [{"label": "All intents", "href": "/"}, *links,
                      {"label": "Statements", "href": "/report/" + entry.key},
                      {"label": "Intent file", "href": "/raw/" + entry.key}],
        }

    def graph_file(self, entry, parts):
        """The bytes of one file of the graph page, and True for a gzip file."""
        name = "/".join(parts) or "index.html"
        if not re.fullmatch(r"[a-z-]+\.(?:html|css|js)|graph/(?:first|full)/\d+/[a-z]+\d*\.json", name):
            raise KeyError()
        shelf = self.names if name.startswith("graph/full/") else self.pages
        path = shelf.path(entry) / name
        if parts[:1] == ["graph"]:
            return path.with_name(path.name + ".gz").read_bytes(), True
        return path.read_bytes(), False


def waiting(entry, status):
    return BROWSER + ("""
<title>Semilla · Preparing review</title><style>
body{font:16px/1.5 system-ui;background:#f7f8f4;color:#172e29;margin:8vh auto;width:min(92vw,650px)}
nav{display:flex;flex-wrap:wrap;gap:14px}a{color:#176550}h1{font-size:clamp(20px,4vw,32px);overflow-wrap:anywhere}
progress{accent-color:#176550;width:100%}section{margin-top:42px}
</style></head><body data-status='""" + status + entry.key + """'>""" + entry.nav() + "<section><h1>" + html.escape(entry.title) +
        """</h1><progress></progress><p role=status>Preparing the review…</p>
<a href="?retry=1" hidden>Try again</a></section><script>
async function poll(){
  try {
    const response=await fetch(document.body.dataset.status);
    const state=await response.text();
    if(state==='ready'){location.replace(location.pathname);return;}
    const message={queued:'Waiting for the previous report…',busy:'The review queue is full. Retrying…',
      building:'Comparing both revisions. Large changes can take several minutes.',
      error:'Could not build this review. You can still open the intent file.'};
    document.querySelector('p').textContent=message[state]||'Reconnecting…';
    if(state==='error'){document.querySelector('progress').hidden=true;document.querySelector('section a').hidden=false;return;}
  } catch {}
  setTimeout(poll,1600);
}
poll();
</script></body></html>""").encode()


class Handler(BaseHTTPRequestHandler):
    def reply(self, body, kind="text/html", status=200, compressed=False, policy=REPORT_POLICY):
        if compressed and "gzip" not in self.headers.get("Accept-Encoding", ""):
            body, compressed = gzip.decompress(body), False
        self.send_response(status)
        self.send_header("Content-Type", kind + "; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "private, no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Security-Policy", policy)
        if compressed:
            self.send_header("Content-Encoding", "gzip")
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def do_GET(self):
        try:
            self.route()
        except (BrokenPipeError, ConnectionResetError):
            return
        except (KeyError, ValueError, OSError, subprocess.SubprocessError):
            self.reply(b"Unknown review or unavailable file", "text/plain", 404)

    do_HEAD = do_GET

    def route(self):
        catalog = self.server.catalog
        url = urlsplit(self.path)
        if url.path == "/":
            return self.reply(INDEX.read_bytes())
        if url.path == "/catalog.json":
            return self.reply(catalog.manifest, "application/json", compressed=True)
        parts = url.path.split("/")
        if parts[1] == "intent" and len(parts) > 2:
            return self.graph(catalog, catalog.entries[parts[2]], parts[3:], url)
        if len(parts) not in (3, 4):
            raise KeyError()
        op, key = parts[1:3]
        entry = catalog.entries[key]
        if op == "symbols" and len(parts) == 4:
            if not catalog.syntax_slots.acquire(blocking=False):
                return self.reply(b"Busy", "text/plain", 503)
            try:
                query = parse_qs(url.query)
                data = catalog.symbols.query(entry, parts[3], query["file"][0], int(query["offset"][0]))
                return self.reply(json.dumps(data).encode(), "application/json")
            finally:
                catalog.syntax_slots.release()
        if op == "syntax" and len(parts) == 4:
            if not catalog.syntax_slots.acquire(blocking=False):
                return self.reply(b"Busy", "text/plain", 503)
            try:
                payload = entry.syntax(parts[3], parse_qs(url.query)["file"][0], catalog.binary)
                return self.reply(gzip.compress(payload, 3), "application/json", compressed=True)
            finally:
                catalog.syntax_slots.release()
        if len(parts) != 3:
            raise KeyError()
        if op == "raw":
            return self.reply(entry.intent.read_bytes(), "text/plain")
        if op == "status":
            return self.reply(catalog.pages.state(entry).encode(), "text/plain")
        if op == "report-status":
            return self.reply(catalog.reports.state(entry).encode(), "text/plain")
        if op != "report":
            raise KeyError()
        if catalog.reports.state(entry, url.query == "retry=1") != "ready":
            return self.reply(waiting(entry, "/report-status/"), status=202)
        return self.reply(catalog.reports.path(entry).read_bytes(), compressed=True)

    def graph(self, catalog, entry, parts, url):
        """The graph page of one review. Its addresses are relative, so it needs the last slash."""
        if not parts:
            self.send_response(308)
            self.send_header("Location", "/intent/" + entry.key + "/")
            self.send_header("Content-Length", "0")
            return self.end_headers()
        if catalog.pages.state(entry, url.query == "retry=1") != "ready":
            return self.reply(waiting(entry, "/status/"), status=202)
        if parts == ["graph", "state.json"]:
            return self.reply(json.dumps(catalog.graph_state(entry)).encode(), "application/json", policy=GRAPH_POLICY)
        parts = [part for part in parts if part]
        body, compressed = catalog.graph_file(entry, parts)
        kind = GRAPH_TYPES[Path(parts[-1]).suffix] if parts else "text/html"
        return self.reply(body, kind, compressed=compressed, policy=GRAPH_POLICY)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bind", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=7381)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/semilla")
    parser.add_argument("--git-dir", type=Path, help="Common Git directory for Semilla history")
    parser.add_argument("--repos", type=Path, action="append", default=[])
    parser.add_argument("--cache", type=Path, default=ROOT / ".semilla/intent-browser")
    args = parser.parse_args()
    address = ipaddress.IPv4Address(args.bind)
    if not (address.is_loopback or address in ipaddress.IPv4Network("100.64.0.0/10")):
        parser.error("Use loopback or the Tailscale IPv4 address")
    git = args.git_dir or Path(subprocess.check_output(["git", "-C", ROOT, "rev-parse", "--path-format=absolute", "--git-common-dir"], text=True).strip())
    own = sorted(rows(TABLES / "dogfood", git, []), key=lambda e: int(e.key), reverse=True)
    upstream = sorted(rows(TABLES / "upstream", git, args.repos), key=lambda e: e.label.lower())
    with ThreadingHTTPServer((args.bind, args.port), Handler) as server:
        server.catalog = Catalog(args.binary.resolve(), args.cache, own + upstream)
        server.serve_forever()


if __name__ == "__main__":
    main()
