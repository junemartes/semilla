#!/usr/bin/env bash
# Replay one PR intent, including the review properties that the historical set measures.
set -euo pipefail

if [[ $# -lt 3 || $# -gt 4 ]]; then
    echo "usage: scripts/dogfood-review.sh OLD_COMMIT NEW_COMMIT INTENT [REVIEW_OUTPUT]" >&2
    exit 2
fi
if [[ ! -f "$3" ]]; then
    echo "Write the PR intent at $3 from the code diff. Follow the review loop in crates/semilla-transform/tests/dogfood/README.md." >&2
    exit 1
fi
root=$(cd "$(dirname "$0")/.." && pwd -P)
git_dir=${SEMILLA_DOGFOOD_GIT_DIR:-$(git rev-parse --absolute-git-dir)}
old=$(git --git-dir "$git_dir" rev-parse --verify --end-of-options "$1^{commit}")
new=$(git --git-dir "$git_dir" rev-parse --verify --end-of-options "$2^{commit}")
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
cp -- "$3" "$scratch/change.intent"
printf 'pr\t.\t%s\t%s\tchange.intent\topen\n' "$old" "$new" > "$scratch/list.tsv"
bin=${SEMILLA_TRANSFORM_BIN:-"$root/target/release/spike-transform"}
"$bin" check-intents "$scratch/change.intent"
if ! "$bin" set "$scratch/list.tsv" --git-dir "$git_dir" --cache "$scratch/trees" --deny-warnings --timeout 900 --view no --out "$scratch/result"; then
    # The set summary names one failed property. The strict check gives every open warning
    # with its statement and its two source locations.
    if [[ -d "$scratch/trees/tree-v2/$old" && -d "$scratch/trees/tree-v2/$new" ]]; then
        "$bin" check --deny-warnings "$scratch/trees/tree-v2/$old" "$scratch/trees/tree-v2/$new" "$scratch/change.intent" || true
    fi
    exit 1
fi
if ! awk '$1 == "pr" && $2 == "EQUAL" { passed = 1 } END { exit !passed }' "$scratch/result"; then
    echo "The PR needs an EQUAL replay." >&2
    exit 1
fi
if ! "$bin" notes --deny "part text" "$scratch/trees/tree-v2/$old" "$scratch/trees/tree-v2/$new" "$scratch/change.intent"; then
    echo "Each part of a long step needs a substep with its own text: see the notes \`part text\`." >&2
    exit 1
fi
if (( $# == 4 )); then
    "$bin" review "$scratch/trees/tree-v2/$old" "$scratch/trees/tree-v2/$new" "$scratch/change.intent" > "$scratch/review"
    cp -- "$scratch/review" "$4"
fi
