"""Ask rust-analyzer about many places of a source tree."""
import json
import subprocess
import sys
import threading
import time

OPTIONS = {"checkOnSave": False, "cachePriming": {"enable": False}, "files": {"watcher": "server"}, "numThreads": 6}
CAPABILITIES = {"experimental": {"serverStatusNotification": True, "hoverRange": True}, "workspace": {"configuration": True},
                "textDocument": {"typeDefinition": {"linkSupport": True}, "definition": {"linkSupport": True}, "hover": {"contentFormat": ["markdown"]}}}


class Analyzer:
    def __init__(self, tree):
        self.server = subprocess.Popen(["rust-analyzer"], cwd=tree, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.lock, self.slots, self.ready, self.answers, self.count, self.state = threading.Lock(), threading.Semaphore(64), threading.Event(), {}, 0, {}
        threading.Thread(target=self.read, daemon=True).start()
        self.send({"id": 0, "method": "initialize", "params": {"processId": None, "rootUri": tree.as_uri(), "initializationOptions": OPTIONS, "capabilities": CAPABILITIES}})
        while 0 not in self.answers:
            time.sleep(.05)
        self.send({"method": "initialized", "params": {}})
        if not self.ready.wait(150):
            sys.exit(f"rust-analyzer is not ready: {self.state}")
        self.lines = {}

    def send(self, message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode()
        with self.lock:
            self.server.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
            self.server.stdin.flush()

    def read(self):
        while True:
            size = 0
            while (head := self.server.stdout.readline().strip()):
                if head.lower().startswith(b"content-length"):
                    size = int(head.split(b":")[1])
            if not size:
                return
            message = json.loads(self.server.stdout.read(size))
            if message.get("method") == "experimental/serverStatus":
                self.state.update(message["params"])
                if message["params"]["quiescent"]:
                    self.ready.set()
            elif "method" in message and "id" in message:
                wanted = message["params"].get("items", []) if message["method"] == "workspace/configuration" else None
                self.send({"id": message["id"], "result": [OPTIONS for _ in wanted] if wanted is not None else None})
            elif "id" in message:
                self.answers[message["id"]] = message
                self.slots.release()

    def source(self, path):
        if path not in self.lines:
            self.lines[path] = path.read_bytes().split(b"\n")
        return self.lines[path]

    def ask(self, method, places, limit=480):
        """The answer of `textDocument/METHOD` for each (path, line from 1, first byte). An error is None."""
        first, began = self.count + 1, time.time()
        for path, line, at in places:
            self.slots.acquire()
            self.count += 1
            column = len(self.source(path)[line - 1][:at].decode(errors="ignore").encode("utf-16-le")) // 2
            self.send({"id": self.count, "method": f"textDocument/{method}", "params": {"textDocument": {"uri": path.as_uri()}, "position": {"line": line - 1, "character": column}}})
        while any(k not in self.answers for k in range(first, self.count + 1)):
            if self.server.poll() is not None or time.time() - began > limit:
                sys.exit(f"rust-analyzer stopped: {len(self.answers)} answers")
            time.sleep(.05)
        out = [self.answers.pop(k).get("result") for k in range(first, self.count + 1)]
        print(f"{method}: {len(places)} answers in {time.time() - began:.0f} s, {sum(x is None for x in out)} empty", flush=True)
        return out

    def types(self, ranges, limit=480):
        """The type of each expression (path, line, first byte, last line, last byte), as rust-analyzer writes it, or None."""
        first, began = self.count + 1, time.time()

        def place(path, line, at):
            return {"line": line - 1, "character": len(self.source(path)[line - 1][:at].decode(errors="ignore").encode("utf-16-le")) // 2}

        for path, line, at, last, end in ranges:
            self.slots.acquire()
            self.count += 1
            self.send({"id": self.count, "method": "textDocument/hover", "params": {"textDocument": {"uri": path.as_uri()}, "position": {"start": place(path, line, at), "end": place(path, last, end)}}})
        while any(k not in self.answers for k in range(first, self.count + 1)):
            if self.server.poll() is not None or time.time() - began > limit:
                sys.exit(f"rust-analyzer stopped: {len(self.answers)} answers")
            time.sleep(.05)
        out = [((self.answers.pop(k).get("result") or {}).get("contents") or {}).get("value") for k in range(first, self.count + 1)]
        print(f"types: {len(ranges)} answers in {time.time() - began:.0f} s, {sum(x is None for x in out)} empty", flush=True)
        return out

    def target(self, link):
        """The place of a definition: (path, line from 1, first byte, name)."""
        from pathlib import Path
        from urllib.parse import unquote
        path = Path(unquote(link["targetUri"][7:]))
        at = link["targetSelectionRange"]["start"]
        raw = self.source(path)[at["line"]]
        text = raw.decode(errors="ignore").encode("utf-16-le")
        before, rest = text[:at["character"] * 2].decode("utf-16-le"), text[at["character"] * 2:].decode("utf-16-le")
        name = rest[2:] if rest.startswith("r#") else rest
        word = "".join(ch if ch.isalnum() or ch == "_" else " " for ch in name[:80]).split(" ")[0]
        return path, at["line"] + 1, len(before.encode()) + (len(rest) - len(name)), word

    def close(self):
        self.send({"id": 10 ** 9, "method": "shutdown"})
        time.sleep(.3)
        self.send({"method": "exit"})
        self.server.wait(10)
