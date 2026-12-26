"""Results of the intent library: each one is made one time and then read from the cache."""
import concurrent.futures
import logging
import shutil
import tempfile
import threading
from collections import OrderedDict
from pathlib import Path

CACHE_LIMIT = 512 * 1024**2
QUEUE_LIMIT = 12
ERROR_LIMIT = 100


class Shelf:
    """The results of one kind. `make(entry, folder)` writes a file or a folder and gives its path."""

    def __init__(self, cache, prefix, suffix, workers, make):
        self.cache, self.prefix, self.suffix, self.make = cache, prefix, suffix, make
        self.workers = concurrent.futures.ThreadPoolExecutor(max_workers=workers)
        self.lock = threading.Lock()
        self.pending = {}
        self.errors = OrderedDict()
        self.trim()

    def path(self, entry):
        return self.cache / (self.prefix + "-" + entry.digest + self.suffix)

    def trim(self):
        """Remove the oldest results of this kind above the limit."""
        results = sorted(self.cache.glob("*" + self.suffix), key=lambda f: f.stat().st_mtime, reverse=True)
        used = 0
        for path in results:
            parts = path.rglob("*") if path.is_dir() else [path]
            used += sum(part.stat().st_size for part in parts)
            if used <= CACHE_LIMIT:
                continue
            if path.is_dir():
                shutil.rmtree(path)
            else:
                path.unlink()

    def generate(self, entry):
        try:
            with tempfile.TemporaryDirectory(dir=self.cache) as temp:
                result = self.make(entry, Path(temp))
                with self.lock:
                    result.replace(self.path(entry))
                    self.trim()
        except Exception:
            logging.exception("Could not review %s", entry.key)
            with self.lock:
                self.errors[entry.key] = True
                if len(self.errors) > ERROR_LIMIT:
                    self.errors.popitem(last=False)
        finally:
            with self.lock:
                self.pending.pop(entry.key, None)

    def state(self, entry, retry=False):
        """The state of the result. A result that is not there starts now."""
        with self.lock:
            if self.path(entry).exists():
                self.path(entry).touch()
                return "ready"
            if retry:
                self.errors.pop(entry.key, None)
            if entry.key in self.errors:
                return "error"
            if entry.key not in self.pending:
                if len(self.pending) >= QUEUE_LIMIT:
                    return "busy"
                self.pending[entry.key] = self.workers.submit(self.generate, entry)
            return "building" if self.pending[entry.key].running() else "queued"
