#!/usr/bin/env python3
"""Check the upstream PR catalog or replay its intents against the pinned Git trees."""
import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CASES = ROOT / "crates/semilla-transform/tests/upstream"
MANIFEST = CASES / "list.tsv"
PROPERTIES = {"named=yes", "origins=yes", "nodes=yes", "lines=yes", "view-statements=yes", "view-places=yes", "map-full=yes"}


def catalog():
    rows = {}
    paths = set()
    for number, line in enumerate(MANIFEST.read_text().splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        key, repo, old, new, intent, split, url = line.split("\t")
        match = re.fullmatch(r"https://github\.com/([\w.-]+)/([\w.-]+)/pull/([1-9]\d*)", url)
        if not match:
            raise ValueError(f"{MANIFEST}:{number} has an invalid upstream PR URL")
        owner, project, pr = match.groups()
        slug = f"{owner}--{project}"
        if (key, repo, intent, split) != (f"{slug}-{pr}", f"repositories/{slug}.git", f"{slug}/{pr}.intent", "open"):
            raise ValueError(f"{key} disagrees with its upstream identity")
        if old == new or not all(re.fullmatch(r"[a-f0-9]{40}", sha) for sha in (old, new)):
            raise ValueError(f"{key} needs two distinct full commit hashes")
        if key in rows:
            raise ValueError(f"duplicate PR {key}")
        rows[key] = (repo, f"https://github.com/{owner}/{project}.git", old, new)
        paths.add(CASES / intent)
    difference = paths.symmetric_difference(CASES.glob("*--*/*.intent"))
    if difference or not rows:
        raise ValueError(f"manifest and numbered intents disagree: {sorted(map(str, difference))}")
    return rows


def prepare(rows, offline):
    groups = defaultdict(set)
    for repo, url, old, new in rows.values():
        groups[(CASES / repo, url)].update((old, new))
    for (repository, url), commits in groups.items():
        if not repository.is_dir():
            if offline:
                raise ValueError(f"missing repository {repository}")
            repository.parent.mkdir(exist_ok=True)
            subprocess.run(["git", "init", "--bare", "--quiet", repository], check=True)
        git = ["git", "--git-dir", str(repository)]
        missing = [sha for sha in sorted(commits) if subprocess.run(
            [*git, "cat-file", "-e", sha + "^{commit}"], stderr=subprocess.DEVNULL
        ).returncode]
        if offline and missing:
            raise ValueError(f"{repository.name} is missing {missing[0]}")
        for i in range(0, len(missing), 32):
            refs = [f"{sha}:refs/semilla/{sha}" for sha in missing[i:i + 32]]
            subprocess.run([*git, "fetch", "--quiet", "--no-tags", "--depth=1", url, *refs], check=True)


def patch_signature(patch):
    identity = subprocess.check_output(["git", "patch-id", "--stable"], input=patch).split()
    if len(identity) != 2:
        raise ValueError("expected one nonempty Git patch")
    # Patch IDs ignore whitespace. Compare the signed lines in each hunk as well.
    files = {}
    in_hunk = False
    for line in patch.splitlines(keepends=True):
        if line.startswith(b"diff --git "):
            name = line.rstrip(b"\r\n")
            if name in files:
                raise ValueError("the patch has duplicate file headers")
            files[name] = []
            in_hunk = False
        elif line.startswith(b"@@ "):
            in_hunk = True
        elif in_hunk and line.startswith((b"+", b"-", b"\\ No newline")):
            files[name].append(line)
    return identity[0], files


def source_check(key, row):
    repo, url, old, new = row
    project = url.removeprefix("https://github.com/").removesuffix(".git")
    pr = key.rsplit("-", 1)[1]
    upstream = subprocess.check_output(["gh", "api", "-H", "Accept: application/vnd.github.diff",
                                       f"repos/{project}/pulls/{pr}"])
    local = subprocess.check_output(["git", "--git-dir", CASES / repo, "diff", "--no-ext-diff",
                                    "--no-color", "-M", old, new])
    if patch_signature(upstream) != patch_signature(local):
        raise ValueError(f"{key}: the pinned diff disagrees with the original PR")


def replay(args, key):
    # The set runner keeps each unpacked tree until exit. A process per PR bounds disk use.
    with tempfile.TemporaryDirectory() as temp:
        report = Path(temp) / "results"
        cmd = [args.bin, "set", MANIFEST, "--only", key, "--view", "yes",
               "--deny-warnings", "--timeout", "900", "--out", report]
        result = subprocess.run(cmd, stdout=subprocess.PIPE, text=True)
        if result.returncode:
            raise ValueError(f"{key} failed\n{result.stdout}")
        lines = report.read_text().splitlines()
        outcomes = [line for line in lines if line.startswith(key + " ")]
        fields = outcomes[0].split() if len(outcomes) == 1 else []
        if (fields[1:2] != ["EQUAL"] or not PROPERTIES.issubset(fields)
                or not any(f.startswith("warnings=open:0,") for f in fields)):
            raise ValueError(f"{key} had an incomplete replay\n" + "\n".join(lines))
        return outcomes[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-list", action="store_true", help="validate registrations without Git; add --bin to check the parsed intent explanations")
    parser.add_argument("--only", metavar="ID", help="replay a single registered PR")
    parser.add_argument("--offline", action="store_true", help="require both commits to be cached")
    parser.add_argument("--verify-source", action="store_true", help="also check the original PR patch using gh api")
    parser.add_argument("--jobs", type=int, default=1, help="maximum number of concurrent replays")
    parser.add_argument("--bin", help="checker executable for replay or optional intent checks with --check-list")
    args = parser.parse_args()
    rows = catalog()
    if args.check_list:
        if args.bin:
            subprocess.run([args.bin, "check-intents", MANIFEST], check=True)
        print(f"{len(rows)} upstream PRs across {len({r[0] for r in rows.values()})} repositories")
        return
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if args.only:
        if args.only not in rows:
            parser.error(f"unknown PR {args.only}")
        rows = {args.only: rows[args.only]}
    args.bin = args.bin or os.environ.get("SEMILLA_TRANSFORM_BIN", ROOT / "target/release/spike-transform")
    subprocess.run([args.bin, "check-intents", MANIFEST], check=True)
    prepare(rows, args.offline)

    def check(key):
        if args.verify_source:
            source_check(key, rows[key])
        return replay(args, key)

    with ThreadPoolExecutor(args.jobs) as pool:
        for report in pool.map(check, rows):
            print(report, flush=True)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
