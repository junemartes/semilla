"""How a language server reads the sources of one Git revision, for each language.

Each language is a subclass of `Project` in `LANGUAGES`. No configuration of the input reaches a server, except
the text of each `package.json`. Nothing here runs a package manager or a build tool.
"""
import glob
import json
import os
import re
import sys
import tomllib
from pathlib import Path

TOP = Path(".")


def tables(manifests, parse):
    """The manifests that hold a table. Test data of a repository can have a manifest with an error."""
    for path, text in sorted(manifests.items(), key=lambda item: (len(item[0].parts), len(item[0].name), item[0])):
        try:
            data = parse(text)
        except (ValueError, RecursionError):
            continue
        if isinstance(data, dict):
            yield path, data


def table(data, key):
    value = data.get(key)
    return value if isinstance(value, dict) else {}


class Project:
    """The server of a language, and the project description that it reads.

    A subclass gets the folder of the revision, the paths of the sources, and the text of the
    manifests, and it puts the text of each file of the description in `files`."""
    # The variable of the environment that names the program, and the arguments of the program.
    variable, arguments = "", ()
    # The language name of the protocol for each extension of a source.
    languages = {}
    # The names of the manifests: none.
    manifest = re.compile(r"(?!)")
    # The answers to the server: its options at the start, and its settings by section.
    options, settings = {}, {}
    # True for a server that says when it has read the project. An answer before that is empty.
    reports_ready = False

    def __init__(self, root, files, manifests):
        raise NotImplementedError

    def config(self, _file):
        """The files of the description for a question about one source."""
        return self.files


class Rust(Project):
    """rust-analyzer with the crates of the manifests."""
    variable, arguments = "SEMILLA_RUST_ANALYZER", ()
    languages = {".rs": "rust"}
    manifest = re.compile(r"Cargo\.toml")
    options = {"linkedProjects": ["rust-project.json"], "checkOnSave": False, "diagnostics": {"enable": False},
               "procMacro": {"enable": False}, "cargo": {"buildScripts": {"enable": False}}, "cachePriming": {"enable": False}}
    settings = {"rust-analyzer": options}
    reports_ready = True

    def __init__(self, _root, files, manifests):
        manifests = {path.parent: data for path, data in tables(manifests, tomllib.loads)}
        self.files = {"rust-project.json": json.dumps(self.project(files, manifests))}

    @staticmethod
    def project(files, manifests):
        """Describe local crate roots and dependencies without invoking Cargo."""
        crates, libraries, dependencies = [], {}, []
        for folder, manifest in manifests.items():
            package = manifest.get("package", {})
            name = package.get("name", folder.name or "review")
            edition = package.get("edition", "2021")
            if isinstance(edition, dict):
                edition = manifests.get(TOP, {}).get("workspace", {}).get("package", {}).get("edition", "2021")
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


class TypeScript(Project):
    """The language server of the TypeScript compiler (version 7 or later) for TypeScript and JavaScript.

    A folder with path aliases of its own is one project, because two folders can give one alias
    different targets. Each project has a reference to each other project, so the server finds the
    uses of a name in all of them."""
    variable, arguments = "SEMILLA_TSC", ("--lsp", "--stdio")
    languages = {
        ".ts": "typescript", ".mts": "typescript", ".cts": "typescript", ".tsx": "typescriptreact",
        ".js": "javascript", ".mjs": "javascript", ".cjs": "javascript", ".jsx": "javascriptreact",
    }
    manifest = re.compile(r"package\.json|[jt]sconfig.*\.json")
    # The type acquisition runs `npm install` for the dependencies of the input.
    settings = {"js/ts": {"tsserver": {"automaticTypeAcquisition": {"enabled": False}}}}
    compiler = {"allowJs": True, "composite": True, "noEmit": True, "skipLibCheck": True, "jsx": "preserve", "target": "esnext",
                "module": "esnext", "moduleResolution": "bundler", "resolveJsonModule": True, "types": []}

    def __init__(self, root, files, manifests):
        self.root = root
        found = list(tables(manifests, self.parse))
        packages = [(path.parent, data) for path, data in found if path.name == "package.json" and isinstance(data.get("name"), str)]
        names = [data["name"] for _, data in packages]
        self.packages = {}
        for folder, data in packages:
            if names.count(data["name"]) == 1:
                self.packages.update(self.entries(folder, data))
        self.aliases = {TOP: {}}
        for path, data in found:
            if path.name != "package.json" and (aliases := self.paths(path.parent, table(data, "compilerOptions"))):
                self.aliases[path.parent] = {**aliases, **self.aliases.get(path.parent, {})}
        members = {folder: [] for folder in self.aliases}
        for file in sorted(files):
            if "node_modules" not in Path(file).parts:
                members[next(folder for folder in Path(file).parents if folder in members)].append(file)
        self.files = {str(path): text for path, text in manifests.items() if path.name == "package.json"}
        self.files.update((str(folder / "tsconfig.json"), json.dumps(self.project(folder, members))) for folder in members)

    @staticmethod
    def parse(text):
        """JSON with comments and with a comma at the end of a list."""
        for extra in (r"//[^\n]*|/\*.*?\*/", r",(?=\s*[}\]])"):
            text = re.sub(r'"(?:\\.|[^"\\])*"|' + extra, lambda found: found[0] if found[0][0] == '"' else "", text, flags=re.DOTALL)
        return json.loads(text, strict=False)

    @staticmethod
    def paths(folder, compiler):
        """The path aliases of one configuration, with targets from the top of the revision."""
        base = compiler.get("baseUrl")
        start = folder / base if isinstance(base, str) else folder
        aliases = {alias: [start / target for target in targets if isinstance(target, str)]
                   for alias, targets in table(compiler, "paths").items() if isinstance(targets, list)}
        return aliases if start is folder else {"*": [start / "*"], **aliases}

    @classmethod
    def entries(cls, folder, package):
        """The sources of each import path of a package.

        The output of a build is not in the revision, so the file with the same path in `src` comes first.
        A file that the package names can be a small script that loads the output."""
        name, exports = package["name"], package.get("exports")
        if not isinstance(exports, dict) or not all(key.startswith(".") for key in exports):
            exports = {".": [exports, *(package.get(key) for key in ("source", "types", "module", "main"))]}
        paths = {name + "/*": [folder / "src/*", folder / "*"]}
        for key, value in exports.items():
            leaves = cls.leaves(value)
            sources = [re.sub(r"(\.d)?\.[cm]?[jt]sx?$", "", str(Path("src", *Path(leaf).parts[1:] or [leaf]))) for leaf in leaves]
            paths[name + key[1:]] = [folder / path for path in dict.fromkeys(sources + leaves)]
        paths[name] = [folder / "src/index", *paths.get(name, []), folder / "index"]
        return paths

    @classmethod
    def leaves(cls, value):
        if isinstance(value, str):
            return [value]
        parts = value.values() if isinstance(value, dict) else value if isinstance(value, list) else []
        return [leaf for part in parts for leaf in cls.leaves(part)]

    @staticmethod
    def covers(aliases, name):
        parts = [alias.partition("*") for alias in aliases if alias != "*"]
        return any(name.startswith(first) and name.endswith(last) and (star or name == first) for first, star, last in parts)

    def hides(self, file, paths):
        """A script with `declare module "x"` replaces the module `x`. A project compiles such a file only when `x` has no sources."""
        if not file.endswith(".d.ts"):
            return False
        text = (self.root / file).read_text(errors="replace")
        declared = re.findall(r"""^declare\s+module\s+["']([^"']+)""", text, re.MULTILINE)
        return not re.search(r"^(import|export)\b", text, re.MULTILINE) and any(self.covers(paths, name) for name in declared)

    def project(self, folder, members):
        def local(path):
            return "./" + os.path.relpath(path, folder)

        aliases = {}
        for parent in reversed([folder, *folder.parents]):
            aliases.update(self.aliases.get(parent, {}))
        # The compiler prefers an exact path to a pattern, but an alias of the input knows more than the name of a package.
        packages = {name: targets for name, targets in self.packages.items() if not self.covers(aliases, name)}
        paths = {alias: [local(target) for target in targets] for alias, targets in {**packages, **aliases}.items()}
        return {"compilerOptions": {**self.compiler, "paths": paths}, "typeAcquisition": {"enable": False},
                "files": [local(file) for file in members[folder] if not self.hides(file, paths)],
                "references": [{"path": local(other)} for other in members if other != folder]}


class Python(Project):
    """ty with the import roots of the packages of the revision."""
    variable, arguments = "SEMILLA_TY", ("server",)
    languages = {".py": "python", ".pyi": "python"}
    # An environment with no package. With no environment, ty reads the packages of this computer.
    environment = "../environment"

    def __init__(self, _root, files, _manifests):
        packages = {Path(file).parent for file in files if Path(file).stem == "__init__"} - {TOP}
        self.roots = {TOP: set()}
        for file in map(Path, sorted(files)):
            top = next((folder for folder in reversed(file.parents) if folder in packages), file)
            outer = top.parts[:-1]
            if "src" in outer:
                root = Path(*outer[:outer.index("src") + 1])
            elif top in packages:
                root = top.parent
            else:
                continue
            # A folder of tests can have the name of a standard module: `tests/json`.
            if root == TOP or top.relative_to(root).parts[0].removesuffix(".py") not in sys.stdlib_module_names:
                self.roots.setdefault(root, set()).add(top.relative_to(root))

    def config(self, file):
        """Two roots can have a package with one name, such as `tests`. For a file of one, the server does not read the others."""
        own = next(root for root in Path(file).parents if root in self.roots)
        inside = {name for name in self.roots[own] if Path(file).is_relative_to(own / name)}
        rivals = [root / name for root, names in self.roots.items() if root != own for name in names & inside]
        roots = sorted(self.roots, key=lambda root: (bool(rivals) and root != own, len(root.parts), root))
        lines = ["[environment]", "root = " + self.strings(map(str, roots)), "python = " + json.dumps(self.environment),
                 'python-platform = "all"', "[src]", "exclude = " + self.strings(glob.escape(str(path)) for path in sorted(rivals))]
        return {"ty.toml": "\n".join(lines) + "\n", self.environment + "/lib/python3.14/site-packages/README.txt": ""}

    @staticmethod
    def strings(values):
        return json.dumps(list(values), ensure_ascii=False)


LANGUAGES = (Rust, TypeScript, Python)
