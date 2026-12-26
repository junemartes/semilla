#!/usr/bin/env bash
# Spike graph view: build the review page of one change.
#
# Usage: spikes/graph-view/run.sh OLD_COMMIT NEW_COMMIT INTENT WORK_DIR [TITLE]
#
# The script writes the page to WORK_DIR/site. Each other file of WORK_DIR is input for the page.
# rust-analyzer runs the build scripts of the two trees, so use the script only on code that
# you trust. Build semilla first: cargo build -p semilla
set -euo pipefail

if [[ $# -lt 4 || $# -gt 5 ]]; then
    echo "usage: spikes/graph-view/run.sh OLD_COMMIT NEW_COMMIT INTENT WORK_DIR [TITLE]" >&2
    exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
semilla=${SEMILLA_BIN:-"$here/../../target/debug/semilla"}
semilla=$(realpath "$semilla")
intent=$(realpath "$3")
title=${5:-"$1 to $2"}
mkdir -p "$4"
if [[ -n "$(ls -A "$4")" ]]; then
    echo "The folder $4 is not empty. Give a new folder." >&2
    exit 2
fi
work=$(cd "$4" && pwd)
mkdir "$work/old" "$work/new" "$work/site"
git archive "$1" | tar -x -C "$work/old"
git archive "$2" | tar -x -C "$work/new"
cd "$work"

# The checked diff of the intent file, and the types that depend on it.
review() {
    "$semilla" intent review --html report.html old new "$intent" > review.log
    python3 "$here/build/review_data.py" report.html review.json
    python3 "$here/build/exprs.py" old review.json "$semilla" exprs_old.json old
    python3 "$here/build/exprs.py" new review.json "$semilla" exprs.json new
}

# The definition of each name, and the library items that the project uses.
index() {
    (cd new && rust-analyzer scip . --output ../index.scip > ../scip.log 2>&1)
    python3 "$here/build/typedefs.py" new index.scip typedefs.json
    python3 "$here/build/externals.py" new index.scip "$semilla" typedefs.json externals.json
}

review &
first=$!
index &
second=$!
wait "$first"
wait "$second"
python3 "$here/build/graph_build.py" review.json new . index.scip "$semilla" old "$title"
cp "$here"/page/* site/
cp -r graph site/graph
echo "Serve the page: python3 -m http.server --bind 127.0.0.1 --directory $work/site"
