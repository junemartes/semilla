#!/usr/bin/env bash
# Add a pull request to the dogfood set of crates/semilla-transform (see
# crates/semilla-transform/tests/dogfood/README.md).
#
# Usage: scripts/dogfood-add.sh NUMBER COMMIT FILE
#
#   NUMBER  the number of the pull request
#   COMMIT  its merge commit on `main` (the new commit; its first parent is the old commit)
#   FILE    its accepted tree intent file
#
# Strictly replay the merged change before writing the intent and its row to the set.
# SEMILLA_DOGFOOD_GIT_DIR selects the history, which defaults to the workspace repository.
set -euo pipefail

if [ $# -ne 3 ]; then
    echo "usage: scripts/dogfood-add.sh NUMBER COMMIT FILE" >&2
    exit 2
fi
number="$1"
commit="$2"
file="$3"

root="$(cd "$(dirname "$0")/.." && pwd -P)"
set_dir="$(cd "$root/crates/semilla-transform/tests/dogfood" && pwd -P)"
git_dir="${SEMILLA_DOGFOOD_GIT_DIR:-$root/.git}"

fail() {
    echo "dogfood-add.sh: $1" >&2
    exit 1
}

# The output stays in the repository: a data folder that is a link to a different place is
# refused, and so is a number that is not a plain decimal number.
case "$set_dir/" in
    "$root/"*) ;;
    *) fail "the data folder $set_dir is outside the repository $root" ;;
esac
[[ "$number" =~ ^[1-9][0-9]*$ ]] || fail "the number must be a decimal number: $number"
[ -f "$file" ] || fail "no intent file: $file"
target="$set_dir/$number.intent"
if [[ -e "$target" ]] && ! cmp -s -- "$file" "$target"; then
    fail "the registered path $target already contains a different intent"
fi
if cut -f1 "$set_dir/list.tsv" | grep -qx "$number"; then
    fail "list.tsv already has a row for pull request $number"
fi

git() {
    GIT_OPTIONAL_LOCKS=0 command git --git-dir "$git_dir" "$@"
}
full="$(git rev-parse --verify --quiet "$commit^{commit}")" || fail "the commit $commit is not in $git_dir"
git merge-base --is-ancestor "$full" main || fail "the commit $full is not on main"
parent="$(git rev-parse --verify --quiet "$full^1")" || fail "the commit $full has no parent"

SEMILLA_DOGFOOD_GIT_DIR="$git_dir" "$root/scripts/dogfood-review.sh" "$parent" "$full" "$file"

if [[ ! -e "$target" ]]; then
    cp -- "$file" "$target"
fi
printf '%s\t.\t%s\t%s\t%s\topen\n' "$number" "$parent" "$full" "$number.intent" >> "$set_dir/list.tsv"
echo "added pull request $number: $full"
