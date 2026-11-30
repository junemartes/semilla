#!/usr/bin/env bash
# Runs the command `fit` of the spike on each case below `cases/` (or on the cases that the
# arguments name), and compares the result with the file `expect` of the case.
# The environment: RA_FRONT_BIN (the binary) and RA_FRONT_WORK (a folder for the copies).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="${RA_FRONT_WORK:?set RA_FRONT_WORK}"
bin="${RA_FRONT_BIN:?set RA_FRONT_BIN}"
# The copies go only into a folder that the caller made for them: it has the marker file
# `.ra-front-work`. The script removes folders below it, so it refuses each other folder.
if [ ! -f "$work/.ra-front-work" ]; then
  echo "refused: $work has no marker file .ra-front-work" >&2; exit 2
fi
names=("$@")
[ ${#names[@]} -eq 0 ] && names=($(ls "$here/cases"))
pass=0; fail=0
for name in "${names[@]}"; do
  src="$here/cases/$name"
  [ -f "$src/fact" ] || continue
  dst="$work/$name"; rm -rf "$dst"; mkdir -p "$dst"; cp -r "$src/old" "$src/new" "$dst/"
  old_fact="$(sed -n 1p "$src/fact")"; new_fact="$(sed -n 2p "$src/fact")"
  out="$("$bin" fit "$dst/old" "$dst/new" "$old_fact" "$new_fact" "${RA_FRONT_FLAGS:-}" 2>"$dst/stderr" || true)"
  echo "$out" > "$dst/stdout"
  result="$(echo "$out" | sed -n 's/^result: \([a-z]*\).*/\1/p')"
  want="$(cat "$src/expect" 2>/dev/null || echo '?')"
  if [ "$result" = "$want" ]; then pass=$((pass+1)); mark=ok; else fail=$((fail+1)); mark=DIFF; fi
  echo "$mark $name: $result (expect $want)"
done
echo "cases: $pass ok, $fail different"
