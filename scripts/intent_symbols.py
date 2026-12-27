"""One read-only language server for the last requested Git revision and language."""
import json
import logging
import os
import selectors
import signal
import subprocess
import tempfile
import threading
import time
from pathlib import Path
from urllib.parse import unquote, urlsplit

from symbol_projects import LANGUAGES


def snapshot(entry, revision, root, language):
    """Use only the regular source blobs of one language. Never install an input's config, toolchain or symlinks."""
    tree = subprocess.check_output(entry.git("ls-tree", "-rz", revision), timeout=30)
    manifests = {}
    files = set()
    with subprocess.Popen(entry.git("cat-file", "--batch"), stdin=subprocess.PIPE, stdout=subprocess.PIPE) as git:
        for record in tree.split(b"\0"):
            if not record:
                continue
            meta, name = record.split(b"\t", 1)
            mode, kind, oid = meta.split()
            if mode not in (b"100644", b"100755") or kind != b"blob":
                continue
            path = Path(os.fsdecode(name))
            manifest = language.manifest.fullmatch(path.name)
            if path.is_absolute() or ".." in path.parts or not (manifest or path.suffix.lower() in language.languages):
                continue
            git.stdin.write(oid + b"\n")
            git.stdin.flush()
            size = int(git.stdout.readline().split()[-1])
            data = git.stdout.read(size)
            if git.stdout.read(1) != b"\n":
                raise ValueError("Missing blob")
            if manifest:
                manifests[path] = data.decode(errors="replace")
            else:
                files.add(str(path))
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_bytes(data)
        git.stdin.close()
        if git.wait(timeout=10):
            raise ValueError("Source extraction failed")
    return files, manifests


class Analyzer:
    def __init__(self, language, program, entry, revision, file):
        self.temp = tempfile.TemporaryDirectory(prefix="semilla-symbols-")
        self.root = Path(self.temp.name) / "tree"
        self.root.mkdir()
        self.process = None
        self.reader = selectors.DefaultSelector()
        self.pending = bytearray()
        self.serial = 0
        self.language = language
        self.ready = not language.reports_ready
        self.open = set()
        try:
            self.files, manifests = snapshot(entry, revision, self.root, language)
            self.project = language(self.root, self.files, manifests)
            self.config = self.project.config(file)
            for name, text in self.config.items():
                (self.root / name).parent.mkdir(parents=True, exist_ok=True)
                (self.root / name).write_text(text)
            # The working directory has no file of the input: a version manager can read its settings there.
            self.process = subprocess.Popen([program, *language.arguments], cwd=self.temp.name, stdin=subprocess.PIPE,
                                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, start_new_session=True,
                                            env={**os.environ, "RAYON_NUM_THREADS": "2", "GOMAXPROCS": "2"})
            self.reader.register(self.process.stdout, selectors.EVENT_READ)
            self.request("initialize", {"processId": os.getpid(), "rootUri": self.root.as_uri(),
                         "workspaceFolders": [{"uri": self.root.as_uri(), "name": "review"}],
                         "capabilities": {"experimental": {"serverStatusNotification": True}, "workspace": {"configuration": True},
                                          "textDocument": {"hover": {"contentFormat": ["plaintext"]}}},
                         "initializationOptions": language.options})
            self.send({"method": "initialized", "params": {}})
            deadline = time.monotonic() + 60
            while not self.ready:
                self.receive(deadline)
        except BaseException:
            self.close()
            raise

    def serves(self, file):
        return self.project.config(file) == self.config

    def close(self):
        self.reader.close()
        if self.process:
            os.killpg(self.process.pid, signal.SIGKILL)
            self.process.wait()
            self.process.stdin.close()
            self.process.stdout.close()
        self.temp.cleanup()

    def send(self, message):
        data = json.dumps({"jsonrpc": "2.0", **message}).encode()
        self.process.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
        self.process.stdin.flush()

    def read(self, deadline):
        if not self.reader.select(max(0, deadline - time.monotonic())):
            raise TimeoutError(self.language.variable + " timed out")
        chunk = os.read(self.process.stdout.fileno(), 65536)
        if not chunk:
            raise OSError(self.language.variable + " exited")
        self.pending.extend(chunk)

    def receive(self, deadline):
        while b"\r\n\r\n" not in self.pending:
            self.read(deadline)
        header, self.pending = self.pending.split(b"\r\n\r\n", 1)
        size = int(header.split(b"\r\n")[0].split(b":")[1])
        while len(self.pending) < size:
            self.read(deadline)
        message = json.loads(self.pending[:size])
        del self.pending[:size]
        if "method" in message and "id" in message:
            asked = message["method"] == "workspace/configuration"
            self.send({"id": message["id"], "result": [
                self.language.settings.get(item.get("section")) for item in message["params"]["items"]] if asked else None})
        if message.get("method") == "experimental/serverStatus":
            self.ready = message["params"]["quiescent"]
        return message

    def request(self, method, params):
        self.serial += 1
        self.send({"id": self.serial, "method": method, "params": params})
        deadline = time.monotonic() + 45
        while True:
            result = self.receive(deadline)
            if "method" not in result and result.get("id") == self.serial:
                if "error" in result:
                    raise ValueError(result["error"]["message"])
                return result.get("result")

    def locations(self, result):
        items = result if isinstance(result, list) else [result]
        for item in items:
            if not item:
                continue
            uri = urlsplit(item["uri"])
            path = Path(unquote(uri.path))
            if uri.scheme != "file" or not path.is_relative_to(self.root):
                continue
            file = str(path.relative_to(self.root))
            if file not in self.files:
                continue
            pos = item["range"]["start"]
            yield {"file": file, "line": pos["line"] + 1, "column": pos["character"] + 1}

    def query(self, file, offset):
        if file not in self.files:
            raise KeyError(file)
        path = self.root / file
        raw = path.read_bytes()
        if not 0 <= offset < len(raw):
            raise KeyError(offset)
        prefix = raw[:offset].decode()
        uri = path.as_uri()
        if uri not in self.open:
            self.send({"method": "textDocument/didOpen", "params": {"textDocument": {
                "uri": uri, "languageId": self.language.languages[path.suffix.lower()], "version": 1, "text": raw.decode()}}})
            self.open.add(uri)
        position = {"line": prefix.count("\n"), "character": len(prefix.rsplit("\n", 1)[-1].encode("utf-16-le")) // 2}
        params = {"textDocument": {"uri": uri}, "position": position}
        targets = self.request("textDocument/definition", params)
        types = self.request("textDocument/typeDefinition", params)
        usages = self.request("textDocument/references", {**params, "context": {"includeDeclaration": False}})
        hover = self.request("textDocument/hover", params)
        return {"summary": hover["contents"]["value"] if hover else "", "definitions": list(self.locations(targets)),
                "types": list(self.locations(types)), "references": list(self.locations(usages))}


class Symbols:
    """The language servers that the environment names. One runs at a time."""
    def __init__(self):
        self.programs = {suffix: (language, os.environ[language.variable]) for language in LANGUAGES
                         if os.environ.get(language.variable) for suffix in language.languages}
        self.lock = threading.Lock()
        self.analyzer = self.timer = self.key = None

    def stop(self):
        if self.timer:
            self.timer.cancel()
        if self.analyzer:
            self.analyzer.close()
        self.timer = self.analyzer = self.key = None

    def expire(self):
        with self.lock:
            if self.timer is threading.current_thread():
                self.stop()

    def query(self, entry, side, file, offset):
        revision = {"old": entry.old, "new": entry.new}[side]
        language, program = self.programs[Path(file).suffix.lower()]
        key = (entry.repo, revision, language)
        with self.lock:
            try:
                if self.key != key or not self.analyzer.serves(file):
                    self.stop()
                    self.analyzer = Analyzer(language, program, entry, revision, file)
                    self.key = key
                result = self.analyzer.query(file, offset)
                if self.timer:
                    self.timer.cancel()
                self.timer = threading.Timer(300, self.expire)
                self.timer.daemon = True
                self.timer.start()
                return result
            except BaseException as error:
                logging.warning("%s gives no answer: %r", program, error)
                self.stop()
                raise
