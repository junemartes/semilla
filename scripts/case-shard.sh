#!/usr/bin/env bash
# Print the groups of the case set that shard N of K runs, as a list for SEMILLA_CASES.
#
# Usage: scripts/case-shard.sh N K   (N is 1 to K)
#
# Each group (a folder of crates/semilla/tests/cases) is in exactly one shard: the script reads
# the folders, so a new group needs no change here. The groups go to the shards by their count of
# cases, the largest group first, each one to the shard with the fewest cases.

set -euo pipefail

shard="$1"
count="$2"
cases="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/crates/semilla/tests/cases"

for group in "${cases}"/*/; do
    name="$(basename "${group}")"
    printf '%s %s\n' "$(find "${group}" -name '*.case' | wc -l)" "${name}"
done | sort -k1,1nr -k2,2 | awk -v shard="${shard}" -v count="${count}" '
    {
        # SEMILLA_CASES selects a case when its identity (GROUP/NAME) has the text. The text
        # "GROUP/" must select only that group: no group name can end with a different one.
        names[NR] = $2
        best = 1
        for (i = 2; i <= count; i++) if (load[i] + 0 < load[best] + 0) best = i
        load[best] += $1
        if (best == shard) list = list (list == "" ? "" : ",") $2 "/"
    }
    END {
        for (a = 1; a <= NR; a++) for (b = 1; b <= NR; b++)
            if (a != b && length(names[a]) > length(names[b]) && substr(names[a], length(names[a]) - length(names[b]) + 1) == names[b]) {
                print "error: the group name " names[a] " ends with the group name " names[b] > "/dev/stderr"
                exit 1
            }
        print list
    }'
