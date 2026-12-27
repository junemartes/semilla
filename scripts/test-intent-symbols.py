"""The language servers of the library. Set SEMILLA_TSC and SEMILLA_TY to test the answers of the two programs."""
import json
import os
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import quote
from urllib.request import ProxyHandler, build_opener

from intent_browser_fixture import IntentLibrary
from symbol_projects import Python, TypeScript


class SymbolsCase(IntentLibrary):
    def ask(self, file, text):
        """The answer for the name at the start of `text` in the new revision."""
        offset = self.extra[file].encode().index(text.encode())
        url = f"{self.url}/symbols/1/new?file={quote(file)}&offset={offset}"
        with build_opener(ProxyHandler({})).open(url, timeout=60) as response:
            return json.load(response)

    def places(self, file, text, kind="definitions"):
        return sorted((place["file"], place["line"]) for place in self.ask(file, text)[kind])


@unittest.skipUnless(os.environ.get("SEMILLA_TSC"), "Requires TypeScript 7 or later")
class TypeScriptSymbols(SymbolsCase):
    config = '{\n  // Each app has this alias.\n  "compilerOptions": { "paths": { "@/*": ["./src/*"], } },\n}\n'
    extra = {
        "package.json": '{ "private": true, "dependencies": { "left-pad": "1" } }',
        # The published files are the output of a build, and `price.js` only loads it.
        "packages/core/package.json": '{ "name": "@shop/core", "exports": { ".": { "types": "./dist/index.d.ts" }, "./price": "./price.js" } }',
        "packages/core/price.js": 'module.exports = require("./dist/price.js")\n',
        "packages/core/src/index.ts": "export interface Order { total: number }\n"
                                      "export function load(id: string): Order { return { total: id.length } }\n",
        "packages/core/src/price.js": "/** The price with tax. */\nexport const tax = value => value * 1.2\n",
        "packages/core/types/shop.d.ts": 'declare module "@shop/core" { export const nothing: 1 }\n',
        "apps/a/tsconfig.json": config,
        "apps/a/src/label.ts": 'export const label = "a"\n',
        "apps/a/src/main.tsx": 'import { label } from "@/label"\nimport { load } from "@shop/core"\nimport { tax } from "@shop/core/price"\n'
                               "export const first = load(label)\n"
                               'export const Café = () => <b title="é𝒳">{tax(first.total)}</b>\n',
        "apps/b/tsconfig.json": config,
        "apps/b/src/label.ts": 'export const label = "b"\n',
        "apps/b/src/main.js": 'import { label } from "@/label"\nimport { load } from "@shop/core"\nexport const second = load(label)\n',
        "tools/run.ts": 'import { load } from "@shop/core"\nload("x")\n',
        "tools/old.js": 'const { run } = require("./task")\nrun()\n',
        "tools/task.js": "function run() { return 1 }\nmodule.exports = { run }\n",
    }

    def test_definitions_types_and_uses(self):
        source = "packages/core/src/index.ts"
        # This is the first question, so no file of the two apps is open.
        self.assertEqual(self.places(source, "load(", "references"), [
            ("apps/a/src/main.tsx", 4), ("apps/b/src/main.js", 3), ("tools/run.ts", 2)])
        for app, main in (("a", "main.tsx"), ("b", "main.js")):
            main = f"apps/{app}/src/{main}"
            self.assertEqual(self.places(main, "label)"), [(f"apps/{app}/src/label.ts", 1)])
            self.assertEqual([file for file, _ in self.places(f"apps/{app}/src/label.ts", "label", "references")], [main])
            self.assertEqual(self.places(main, "load(label"), [(source, 2)])
        first = self.ask("apps/a/src/main.tsx", "first.total")
        self.assertIn("Order", first["summary"])
        self.assertEqual([(place["file"], place["line"]) for place in first["types"]], [(source, 1)])
        # The position on a line counts UTF-16 units, and a name can come after a character with two of them.
        tax = self.ask("apps/a/src/main.tsx", "tax(first")
        self.assertIn("The price with tax.", tax["summary"])
        self.assertEqual(tax["definitions"], [{"file": "packages/core/src/price.js", "line": 2, "column": 14}])
        # The function, and its name in `module.exports`.
        self.assertEqual(self.places("tools/old.js", "run()"), [("tools/task.js", 1), ("tools/task.js", 2)])

    def test_the_server_starts_no_package_manager(self):
        with tempfile.TemporaryDirectory() as folder:
            trap, mark = Path(folder) / "npm", Path(folder) / "started"
            trap.write_text(f'#!/bin/sh\ntouch "{mark}"\nexit 1\n')
            trap.chmod(0o755)
            with patch.dict(os.environ, {"PATH": folder + os.pathsep + os.environ["PATH"], "XDG_CACHE_HOME": folder}):
                self.ask("tools/old.js", "run()")
                # This script is in no project, so the server makes a project for it.
                self.ask("packages/core/types/shop.d.ts", "nothing")
                time.sleep(1.5)
            self.assertEqual([path.name for path in Path(folder).iterdir()], ["npm"])


@unittest.skipUnless(os.environ.get("SEMILLA_TY"), "Requires ty")
class PythonSymbols(SymbolsCase):
    test = "from shop.order import load\nfrom tests.tool import make\n\nname = 'é𝒳'; first = load(name); make()\n"
    extra = {
        "packages/core/src/shop/__init__.py": "",
        "packages/core/src/shop/order.py": "import json\n\n\nclass Order:\n    total: int = 0\n\n\n"
                                           "def load(name: str) -> Order:\n    \"\"\"Read one order.\"\"\"\n    return Order(**json.loads(name))\n",
        "packages/core/tests/__init__.py": "",
        "packages/core/tests/tool.py": "def make():\n    return 1\n",
        "packages/core/tests/test_order.py": test,
        # A folder of tests can have the name of a standard module.
        "packages/core/checks/json/__init__.py": "def loads(): pass\n",
        "packages/web/tests/__init__.py": "",
        "packages/web/tests/tool.py": "\ndef make():\n    return 2\n",
        "packages/web/tests/test_web.py": test,
        # The environment of ty can have this package, but the revision does not say which version it uses.
        "install.py": "from pip import main\nmain()\n",
    }

    def test_definitions_types_and_uses(self):
        source, tests = "packages/core/src/shop/order.py", ["packages/core/tests/test_order.py", "packages/web/tests/test_web.py"]
        for test, line in zip(tests, (1, 2)):
            tool = str(Path(test).with_name("tool.py"))
            self.assertEqual(self.places(test, "make()"), [(tool, line)])
            self.assertEqual(self.places(tool, "make()", "references"), [(test, 4)])
            self.assertEqual(self.places(test, "load(name"), [(source, 8)])
        self.assertEqual(self.places(source, "load(", "references"), [(test, 4) for test in tests])
        load = self.ask(tests[0], "load(name")
        self.assertIn("Read one order.", load["summary"])
        first = self.ask(tests[0], "first =")
        self.assertIn("Order", first["summary"])
        self.assertEqual([(place["file"], place["line"]) for place in first["types"]], [(source, 4)])
        self.assertIn("Deserialize", self.ask(source, "loads(")["summary"])
        self.assertEqual(self.ask("install.py", "main()")["summary"], "Unknown")


class ProjectTest(unittest.TestCase):
    """The project descriptions, with no server."""
    def test_a_file_reads_the_package_of_its_own_root(self):
        files = {f"{package}/{path}" for package in ("core", "web") for path in ("tests/__init__.py", "tests/tool.py")}
        project = Python(None, files | {"core/shop/__init__.py", "run.py"}, {})
        configs = {file: project.config(file)["ty.toml"].splitlines() for file in ("core/tests/tool.py", "web/tests/tool.py", "run.py")}
        self.assertEqual([lines[1] for lines in configs.values()], [
            'root = ["core", ".", "web"]', 'root = ["web", ".", "core"]', 'root = [".", "core", "web"]'])
        self.assertEqual([lines[-1] for lines in configs.values()], ['exclude = ["web/tests"]', 'exclude = ["core/tests"]', "exclude = []"])
        self.assertEqual(project.config("core/shop/__init__.py"), project.config("run.py"))

    def test_a_source_folder_is_a_root_for_packages_and_modules(self):
        files = {"sdk/src/shop/sdk/__init__.py", "api/src/shop/api/__init__.py", "one/src/single.py", "src/shop/__init__.py"}
        self.assertEqual(Python(None, files, {}).config("src/shop/__init__.py")["ty.toml"].splitlines()[1],
                         'root = [".", "src", "api/src", "one/src", "sdk/src"]')

    def test_a_manifest_with_an_error_or_a_different_shape_is_not_read(self):
        manifests = {Path("a/package.json"): "{", Path("deep/package.json"): "[" * 100_000, Path("b/package.json"): "[]",
                     Path("c/package.json"): '{"name": 1}',
                     Path("d/tsconfig.json"): '{"compilerOptions": []}', Path("e/tsconfig.json"): '{"compilerOptions": {"paths": {"x": 1}}}'}
        config = TypeScript(None, {"main.ts"}, manifests).config("main.ts")
        self.assertEqual(json.loads(config["tsconfig.json"])["compilerOptions"]["paths"], {})

    def test_an_alias_of_the_input_wins_over_a_package(self):
        manifests = {Path("a/package.json"): '{"name": "@shop/core"}', Path("b/package.json"): '{"name": "tools"}',
                     Path("tsconfig.json"): '{"compilerOptions": {"paths": {"@shop/*": ["./source/*"]}}}'}
        config = TypeScript(None, {"main.ts"}, manifests).config("main.ts")
        self.assertEqual(json.loads(config["tsconfig.json"])["compilerOptions"]["paths"], {
            "tools": ["./b/src/index", "./b/index"], "tools/*": ["./b/src/*", "./b/*"], "@shop/*": ["./source/*"]})

    def test_a_text_with_the_signs_of_a_comment_stays(self):
        text = '{ "a": "https://x/*", /* no */ "b": ["*/ //", ], // no\n }'
        self.assertEqual(TypeScript.parse(text), {"a": "https://x/*", "b": ["*/ //"]})


if __name__ == "__main__":
    unittest.main()
