#!/usr/bin/env bash
# Write the tree intent file of a change that changes or removes only case files of the test
# set (`crates/semilla/tests/cases/GROUP/NAME.case`). A case file is not Rust code, so its
# statement has one form: `file "P" changed`, `add file "P"`, or `remove file "P"`.
#
# Usage: cases-intent.sh OLD_DIR NEW_DIR > NNN.intent
#
# Each group gets one step for each kind of edit, with one statement for each file. A changed
# case must get a tree intent file (the file `.semilla/intent/step.intent` in its new text and
# not in its old text): this is the sentence of its step. Steps and statements are sorted. The script stops with an error for a
# file that is not a case file, and for a changed case that does not get a tree intent file.
set -euo pipefail

if [ $# -ne 2 ]; then
    echo "usage: cases-intent.sh OLD_DIR NEW_DIR" >&2
    exit 2
fi
old="$1"
new="$2"
intent=".semilla/intent/step.intent"
export LC_ALL=C

# The relative path of each file of the folder $1, in a stable order.
list() {
    (cd "$1" && find . -type f -not -path './.git/*' -not -path './target/*' -printf '%P\n' | sort)
}

# One line `KIND PATH` for each file that changes, with KIND = changed, added, or removed.
edits() {
    comm -23 <(list "$old") <(list "$new") | sed 's/^/removed /'
    comm -13 <(list "$old") <(list "$new") | sed 's/^/added /'
    comm -12 <(list "$old") <(list "$new") | while IFS= read -r path; do
        if ! cmp -s "$old/$path" "$new/$path"; then
            echo "changed $path"
        fi
    done
}

# Stop for a file that is not a case file, and for a changed case with no new intent file.
check() {
    local kind path
    while read -r kind path; do
        if [[ ! "$path" =~ ^crates/semilla/tests/cases/[^/]+/[^/]+\.case$ ]]; then
            echo "cases-intent.sh: not a case file: $path" >&2
            exit 1
        fi
        if [ "$kind" = changed ] && { ! grep -qF "$intent" "$new/$path" || grep -qF "$intent" "$old/$path"; }; then
            echo "cases-intent.sh: the case does not get a tree intent file: $path" >&2
            exit 1
        fi
        echo "$kind $path"
    done
}

edits | check | sort -t / -k5,5 -k1,1 | awk '
    # One step for each pair (group, kind), in the order of the sorted lines.
    {
        kind = $1; path = $2
        split(path, part, "/")
        key = part[5] " " kind
        if (!(key in total)) order[++n] = key
        if (kind == "changed") line = "    file \"" path "\" changed"
        else if (kind == "added") line = "    add file \"" path "\""
        else line = "    remove file \"" path "\""
        body[key] = body[key] line "\n"
        total[key]++
    }
    END {
        for (i = 1; i <= n; i++) {
            split(order[i], k, " ")
            if (k[2] == "changed") sentence = total[order[i]] " case(s) of the group `" k[1] "` get a tree intent file."
            else if (k[2] == "added") sentence = "The group `" k[1] "` gets " total[order[i]] " new case(s)."
            else sentence = total[order[i]] " case(s) of the group `" k[1] "` are removed."
            if (i > 1) print ""
            printf "step \"%s\" {\n%s}\n", sentence, body[order[i]]
        }
    }
'
