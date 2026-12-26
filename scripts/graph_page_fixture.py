"""Serve the graph page and its data on a loopback port, for the browser tests."""
import base64
import copy
import gzip
import http.server
import json
import mimetypes
import re
import sys
import threading
from pathlib import Path
from urllib.parse import unquote, urlsplit

ASSETS = Path(__file__).resolve().parent.parent / "crates/semilla-ui/assets/graph"
POLICY = ("default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; "
          "img-src 'self' data:; connect-src 'self'")
CALLS, USES, NEW_CALLS, ROWS, TYPES = 7, 8, 9, 10, 13


def read_steps(folder):
    """The folder of the files of each step.

    The folder has the state of a review, or only the files of one step.
    """
    folder = Path(folder)
    root = folder / "graph" if (folder / "graph").is_dir() else folder
    if (root / "index.json").is_file():
        return {1: root}
    state = json.loads((root / "state.json").read_text())
    return {entry["step"]: root / state["data"] / str(entry["step"]) for entry in state["steps"]}


def without_links(rows):
    """The rows with no names and no links."""
    return rows and [[kind, indent, re.sub(r"</?a\b[^>]*>", "", html), *more] if isinstance(html, str)
                     else [kind, indent, html, *more] for kind, indent, html, *more in rows]


def without_facts(index):
    """The data of a step before the names and the types are ready."""
    index = copy.deepcopy(index)
    for member in index["members"]:
        member[CALLS], member[USES], member[NEW_CALLS] = [], [], []
        member[ROWS] = without_links(member[ROWS])
        if len(member) > TYPES:
            member[TYPES] = {}
    return index


class Server(http.server.ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        """A page that closes before the answer is not an error."""
        if not isinstance(sys.exception(), ConnectionError):
            super().handle_error(request, client_address)


class GraphServer:
    """The page at `/review/`, its data, and the requests that the page sent.

    `failing` has the names of the files that give an error. `files` has the content of the files
    that are not on the disk, by their path below `graph/`.
    """

    def __init__(self, data, facts="ready"):
        self.steps = read_steps(data)
        self.failing = set()
        self.files = {}
        self.requests = []
        self.state = {
            "title": "Notes",
            "key": "fixture",
            "steps": [{"step": step, "title": f"Step {step} of the test"} for step in self.steps],
            "facts": facts,
            "note": None,
            "data": "full",
        }
        if facts != "ready":
            self.use_first_data()

    def use_first_data(self):
        """Give the data that has no names and no types."""
        self.state["data"] = "first"
        for step, folder in self.steps.items():
            index = json.loads((folder / "index.json").read_text())
            self.files[f"first/{step}/index.json"] = without_facts(index)
            self.files[f"first/{step}/names.json"] = {}

    def finish(self):
        """The names and the types are ready."""
        self.state = {**self.state, "facts": "ready", "data": "full"}

    def add_step(self, step):
        """Show the same files as one more step."""
        self.steps[step] = self.steps[1]
        self.state["steps"].append({"step": step, "title": f"Step {step} of the test"})

    def __enter__(self):
        owner = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"
            disable_nagle_algorithm = True   # else each answer waits 40 milliseconds

            def do_GET(self):
                owner.answer(self)

            def log_message(self, *args):
                pass

        self.http = Server(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.http.server_port}/review/"
        self.thread = threading.Thread(target=self.http.serve_forever, args=(0.02,), daemon=True)
        self.thread.start()
        return self

    def __exit__(self, *error):
        self.http.shutdown()
        self.http.server_close()
        self.thread.join()

    def answer(self, request):
        path = unquote(urlsplit(request.path).path)
        name = path.removeprefix("/review/") or "index.html"
        self.requests.append(name)
        fails = name.split("/")[-1] in self.failing
        body = self.read(name) if path.startswith("/review/") and not fails else None
        kind = mimetypes.guess_type(name)[0] or "application/octet-stream"
        if body is None:
            self.send(request, 500 if fails else 404, "text/plain", b"This file is not there.")
        else:
            self.send(request, 200, kind, body)

    @staticmethod
    def send(request, status, kind, body):
        request.send_response(status)
        request.send_header("Content-Security-Policy", POLICY)
        request.send_header("Content-Type", kind)
        request.send_header("Content-Length", str(len(body)))
        request.end_headers()
        request.wfile.write(body)

    def read(self, name):
        if not name.startswith("graph/"):
            return read_file(ASSETS / name)
        name = name.removeprefix("graph/")
        if name == "state.json":
            return json.dumps(self.state).encode()
        if name in self.files:
            return json.dumps(self.files[name]).encode()
        _, step, file = name.split("/")
        return read_file(self.steps[int(step)] / file)


def read_file(path):
    return path.read_bytes() if path.is_file() else None


def offline_page(data, state):
    """The page as one file, with the style, the scripts, and the packed data in it."""
    files = {"state.json": state}
    for step, folder in read_steps(data).items():
        files |= {f"{step}/{path.name}": json.loads(path.read_text()) for path in folder.glob("*.json")}
    packed = base64.b64encode(gzip.compress(json.dumps(files).encode())).decode()
    page = (ASSETS / "index.html").read_text()
    page = re.sub(r'<link rel="stylesheet" href="([^"]+)">',
                  lambda link: f"<style>\n{(ASSETS / link[1]).read_text()}</style>", page)
    first, scripts = page.split("<script", 1)
    scripts = re.sub(r'<script src="([^"]+)"></script>',
                     lambda link: f"<script>\n{(ASSETS / link[1]).read_text()}</script>", "<script" + scripts)
    return f'{first}<script type="application/octet-stream" id="graph-data">{packed}</script>\n{scripts}'
