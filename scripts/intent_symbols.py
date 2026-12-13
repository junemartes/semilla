"""One read-only rust-analyzer session for the last requested Git revision."""
import json
import os
import selectors
import subprocess
import tempfile
import threading
import time
import tomllib
from pathlib import Path
from urllib.parse import unquote, urlsplit


def snapshot(entry, revision, root):
    """Use only regular Rust blobs. Never install an input's Cargo config, toolchain or symlinks."""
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
            if path.is_absolute() or ".." in path.parts or (path.suffix != ".rs" and path.name != "Cargo.toml"):
                continue
            git.stdin.write(oid + b"\n")
            git.stdin.flush()
            size = int(git.stdout.readline().split()[-1])
            data = git.stdout.read(size)
            if git.stdout.read(1) != b"\n":
                raise ValueError("Missing blob")
            if path.name == "Cargo.toml":
                try:
                    manifests[path.parent] = tomllib.loads(data.decode())
                except ValueError:
                    continue
            else:
                files.add(str(path))
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_bytes(data)
        git.stdin.close()
        if git.wait(timeout=10):
            raise ValueError("Source extraction failed")
    return files, manifests


def project(files, manifests):
    """Describe local crate roots and dependencies without invoking Cargo."""
    crates, libraries, dependencies = [], {}, []
    for folder, manifest in manifests.items():
        package = manifest.get("package", {})
        name = package.get("name", folder.name or "review")
        edition = package.get("edition", "2021")
        if isinstance(edition, dict):
            edition = manifests.get(Path("."), {}).get("workspace", {}).get("package", {}).get("edition", "2021")
        lib = manifest.get("lib", {})
        roots = [(lib.get("path", "src/lib.rs"), lib.get("name", name), True), ("src/main.rs", name, False)]
        roots.extend((b["path"], b.get("name", name), False) for b in manifest.get("bin", []) if "path" in b)
        seen = set()
        for relative, label, library in roots:
            path = str(folder / relative)
            if path not in files or path in seen:
                continue
            seen.add(path)
            if library:
                libraries[name] = len(crates)
            deps = dict(manifest.get("dependencies", {}))
            if not library:
                deps[name] = {}
            dependencies.append(deps)
            crates.append(dict(display_name=label.replace("-", "_"), root_module=path, edition=edition, deps=[]))
    for crate, deps in zip(crates, dependencies):
        for alias, spec in deps.items():
            package = spec.get("package", alias) if isinstance(spec, dict) else alias
            if package in libraries:
                crate["deps"].append({"crate": libraries[package], "name": alias.replace("-", "_")})
    if not crates:
        for candidate in ("lib.rs", "main.rs", "src/lib.rs", "src/main.rs"):
            if candidate in files:
                crates.append(dict(root_module=candidate, edition="2021", deps=[]))
    return {"crates": crates}


class Analyzer:
    def __init__(self, binary, entry, revision):
        self.temp = tempfile.TemporaryDirectory(prefix="semilla-symbols-")
        self.root = Path(self.temp.name)
        self.process = None
        self.reader = selectors.DefaultSelector()
        self.pending = bytearray()
        self.serial = 0
        self.ready = False
        self.open = set()
        try:
            self.files, manifests = snapshot(entry, revision, self.root)
            (self.root / "rust-project.json").write_text(json.dumps(project(self.files, manifests)))
            self.process = subprocess.Popen([binary], cwd=self.root, stdin=subprocess.PIPE,
                                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                            env={**os.environ, "RAYON_NUM_THREADS": "2"})
            self.reader.register(self.process.stdout, selectors.EVENT_READ)
            options = {"linkedProjects": [str(self.root / "rust-project.json")], "checkOnSave": False,
                       "diagnostics": {"enable": False}, "procMacro": {"enable": False},
                       "cargo": {"buildScripts": {"enable": False}}, "cachePriming": {"enable": False}}
            self.request("initialize", {"processId": os.getpid(), "rootUri": self.root.as_uri(),
                         "capabilities": {"experimental": {"serverStatusNotification": True}},
                         "initializationOptions": options})
            self.send({"method": "initialized", "params": {}})
            deadline = time.monotonic() + 60
            while not self.ready:
                self.receive(deadline)
        except BaseException:
            self.close()
            raise

    def close(self):
        self.reader.close()
        if self.process:
            self.process.kill()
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
            raise TimeoutError("rust-analyzer timed out")
        chunk = os.read(self.process.stdout.fileno(), 65536)
        if not chunk:
            raise OSError("rust-analyzer exited")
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
            self.send({"id": message["id"], "result": None})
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
                "uri": uri, "languageId": "rust", "version": 1, "text": raw.decode()}}})
            self.open.add(uri)
        position = {"line": prefix.count("\n"), "character": len(prefix.rsplit("\n", 1)[-1].encode("utf-16-le")) // 2}
        params = {"textDocument": {"uri": uri}, "position": position}
        targets = self.request("textDocument/definition", params)
        usages = self.request("textDocument/references", {**params, "context": {"includeDeclaration": False}})
        return {"definitions": list(self.locations(targets)), "references": list(self.locations(usages))}


class Symbols:
    def __init__(self, binary):
        self.binary = binary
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
        key = (entry.repo, revision)
        with self.lock:
            try:
                if self.key != key:
                    self.stop()
                    self.analyzer = Analyzer(self.binary, entry, revision)
                    self.key = key
                result = self.analyzer.query(file, offset)
                if self.timer:
                    self.timer.cancel()
                self.timer = threading.Timer(300, self.expire)
                self.timer.daemon = True
                self.timer.start()
                return result
            except BaseException:
                self.stop()
                raise
