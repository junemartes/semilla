#!/usr/bin/env bash
# Mechanical checks for docs/STYLE.md. Exit 0 when every check passes.
# The judgment rules (R1, R3, R4, R5, R6, R7, R9, R10, R14, R15, R16) are
# not checked here. Read the diff against docs/STYLE.md for those.
#
# Usage:
#   style-check.sh                  run each check; exit 1 if one fails
#   style-check.sh --list           print each open finding of the tree, one
#                                   for each line, with no line number
#   style-check.sh --new BASE HEAD  print each finding that the list HEAD has
#                                   more times than the list BASE; exit 1 if
#                                   there is one
set -uo pipefail

# The findings of the list HEAD that the list BASE has fewer times. A list has
# no line number, so a finding that only moves in its file is not new.
new_findings() {
    awk '
        NR == FNR { base[$0]++; next }
        { head[$0]++ }
        END {
            for (finding in head) {
                more = head[finding] - base[finding]
                if (more > 0) { printf "%d new: %s\n", more, finding; found = 1 }
            }
            exit found
        }
    ' "$1" "$2" | sort
    return "${PIPESTATUS[0]}"
}
if [ "${1:-}" = "--new" ]; then
    if new_findings "$2" "$3"; then
        echo "no new style finding."
        exit 0
    fi
    echo "the change adds the style findings above. See docs/STYLE.md." >&2
    exit 1
fi

cd "$(dirname "$0")/.."

failed=0
step() {
    echo "==> $1"
    if ! "${@:2}"; then
        echo "FAILED: $1" >&2
        failed=1
    fi
}

# The open findings of clippy, each one as `clippy FILE: MESSAGE`. The size of a
# long function is not a part of its finding. A run of clippy that fails is a
# finding too, so a tree that does not build never has an empty list.
clippy_list() {
    local log status=0
    log="$(mktemp)"
    cargo clippy --color never --workspace --all-targets --locked --message-format=short -- \
        -W clippy::pedantic -W unreachable_pub > "$log" 2>&1 || status=$?
    grep -E '^[^ ]+:[0-9]+:[0-9]+: (warning|error)' "$log" \
        | sort -u \
        | sed -E 's/^([^:]+):[0-9]+:[0-9]+: (warning|error): /clippy \1: /; s/\([0-9]+\/[0-9]+\)/(N\/M)/'
    rm -f "$log"
    if [ "$status" -ne 0 ]; then
        echo "clippy: the run of clippy fails"
    fi
}

# The files with a format difference, each one as `fmt FILE`.
fmt_list() {
    cargo fmt --all -- --check 2>&1 \
        | grep '^Diff in' \
        | sed -E "s/^Diff in //; s/:[0-9]+:\$//; s#^${PWD}/##; s/^/fmt /" \
        | sort -u
}

if [ "${1:-}" != "--list" ]; then
    # R11, R2 (too_many_lines at the threshold in clippy.toml), R8 (unreachable_pub).
    step "clippy pedantic" cargo clippy --workspace --all-targets --locked -- \
        -D warnings -W clippy::pedantic -D unreachable_pub

    step "rustfmt" cargo fmt --all -- --check
fi

# Test files, test data, and comment lines are exempt.
EXEMPT='/tests?/|_tests?\.rs:|/tests\.rs:|^spikes/s1/cases/|^[^:]+[:-][0-9]+[:-]\s*//'

# R9, R13, R6, R11: patterns that a lint cannot express. Semilla reads Rust
# code, so a test fixture holds Rust code in strings. A match inside a string
# literal is not a use: an odd count of quote marks before the match on its
# line marks a string.
PATTERN='debug_assert!|\.max\(1\)|(^|[^A-Za-z0-9_])dyn[[:space:]]+[A-Za-z_(]|allow\(clippy::too_many_arguments\)'
LANGUAGE='(^|[^A-Za-z0-9_])Lang::[A-Z][A-Za-z]*[a-z]'
outside_strings() {
    PATTERN="$PATTERN" awk '{
        head = $0
        sub(/^[^:]+:[0-9]+:/, "", head)
        if (!match(head, ENVIRON["PATTERN"])) next
        before = substr(head, 1, RSTART - 1)
        gsub(/\\./, "", before)
        if (gsub(/"/, "", before) % 2 == 0) print
    }'
}
forbidden() {
    local hits
    hits="$(grep -rnE --include='*.rs' -e "$PATTERN" crates spikes 2>/dev/null \
        | grep -vE "$EXEMPT" | outside_strings || true)"
    # `Box<` and `dyn` split over two lines by rustfmt: report the file and
    # the line of the `Box<`.
    local wrapped
    wrapped="$(grep -rnE --include='*.rs' -A1 -e 'Box<$' crates spikes 2>/dev/null \
        | grep -E -B1 '^[^:]+-[0-9]+-\s*dyn ' \
        | grep -E ':[0-9]+:' \
        | grep -vE "$EXEMPT" || true)"
    hits="${hits}${wrapped:+$'\n'$wrapped}"
    # Only the module of the languages names one: other code asks `Lang` for the
    # fact that it needs. The words of an intent file have the tokens of Rust.
    local named
    named="$(grep -rnE --include='*.rs' -e "$LANGUAGE" crates 2>/dev/null \
        | grep -vE "$EXEMPT|/tests_[a-z0-9_]+\.rs:|^crates/semilla-syntax/src/lang[./]|const HOST: Lang" \
        | PATTERN="$LANGUAGE" outside_strings || true)"
    hits="${hits}${named:+$'\n'$named}"
    if [ -n "$hits" ]; then
        echo "$hits"
        return 1
    fi
}

# [R160-9] The crates of the compiled level (design 160). No crate outside this group depends
# on one of them. The one exception is the program: it names `semilla-compiled` as the optional
# dependency of its feature `compiled`. The dependencies of the tests and the spikes are not a
# part of the rule.
LEVEL_GROUP='semilla-(verify|normal|mir|compiled)'
boundary() {
    local manifests hits
    manifests="$(ls crates/*/Cargo.toml | grep -vE "^crates/$LEVEL_GROUP/")"
    # shellcheck disable=SC2086
    hits="$(awk -v group="^$LEVEL_GROUP([ =.]|\$)" '
        FNR == 1 { section = "" }
        /^\[/ { section = $0; next }
        section != "[dependencies]" || $0 !~ group { next }
        FILENAME == "crates/semilla/Cargo.toml" && /^semilla-compiled = .*optional = true/ { next }
        { print FILENAME ":" FNR ": " $0 }
    ' $manifests)"
    if [ -n "$hits" ]; then
        echo "$hits"
        return 1
    fi
}

if [ "${1:-}" = "--list" ]; then
    clippy_list
    fmt_list
    # Each forbidden pattern as `forbidden FILE: CODE LINE`.
    forbidden | sed -E 's/^([^:]+):[0-9]+:[[:space:]]*/forbidden \1: /'
    exit 0
fi

step "forbidden patterns (debug_assert!, .max(1), dyn, allow(too_many_arguments), a language by name)" forbidden
step "the boundary of the compiled level (a dependency on its crates from a crate outside)" boundary

if [ "$failed" -ne 0 ]; then
    echo "style check failed. See docs/STYLE.md." >&2
    exit 1
fi
echo "style check passed."
