#!/usr/bin/env bash
# Scans every commit, not only the last one, for what must never be published from here: local
# paths, internal links and hosts, private and loopback addresses, tokens, trailers, names of
# datasets and providers whose results aren't released, identifiers of real publisher texts, and
# binary files. It reads each commit's
# whole tree: every file, every path, every link target and every byte for a NUL; and its message
# and its author and committer lines. It prints where each finding is and its category, but not the
# text it found; a tree-entry is a line of `git ls-tree -r <commit>`.
# It's a heuristic gate: it matches patterns line by line, so a leak split across two lines, or
# written in a form no pattern names, passes.
#
# usage: scripts/scan-history.sh [<revision range>] [--patterns <file>]
#   <revision range>   what git rev-list takes; default: every commit reachable from HEAD
#   --patterns <file>  more categories, one "<category><TAB><extended regex>" per line, such as the
#                      digests of private packages, which this repository must not name itself
# Every pattern matches case-insensitively. Each is written so that it doesn't match itself.
# Exit 0 when nothing was found, 1 when something was, 2 when the scan couldn't run.
set -uo pipefail

fail() { echo "scan-history: $*" >&2; exit 2; }

range=HEAD extra=
while [[ $# -gt 0 ]]; do
    case $1 in
    --patterns) [[ $# -ge 2 && -n $2 ]] || fail "--patterns takes a file"; extra=$2; shift 2 ;;
    -*) fail "unknown option $1" ;;
    *) range=$1; shift ;;
    esac
done
git rev-parse --git-dir >/dev/null 2>&1 || fail "not inside a git repository"

patterns=(
    $'local-path\t(^|[^[:alnum:]_.~-])/(t[m]p|h[o]me|U[s]ers|private/v[a]r|r[o]ot)/'
    $'local-path\t(^|[^[:alnum:]_-])\\.a[m]p/'
    $'local-path\t(^|[^[:alnum:]_.-])~/[[:alnum:]._-]'
    $'local-path\t%2F(t[m]p|h[o]me|U[s]ers|private%2Fv[a]r|r[o]ot)%2F'
    $'internal-link\tamp[c]ode\\.com'
    $'internal-link\tona[m]p'
    $'internal-host\t[[:alnum:]-]\\.(inte[r]nal|co[r]p|lo[c]al)([^[:alnum:]_-]|$)'
    $'private-address\t(^|[^[:alnum:].])(1[0]|12[7])\\.[0-9]{1,3}\\.[0-9]{1,3}\\.[0-9]{1,3}([^[:alnum:].]|$)'
    $'private-address\t(^|[^[:alnum:].])17[2]\\.(1[6-9]|2[0-9]|3[01])\\.[0-9]{1,3}\\.[0-9]{1,3}([^[:alnum:].]|$)'
    $'private-address\t(^|[^[:alnum:].])19[2]\\.168\\.[0-9]{1,3}\\.[0-9]{1,3}([^[:alnum:].]|$)'
    $'private-address\t(^|[^[:alnum:]:])::[1]([^[:alnum:]:]|$)'
    $'private-address\t(^|[^[:alnum:]:])(fe[89ab]|f[cd][0-9a-f])[0-9a-f]:[0-9a-f]{0,4}:'
    $'token\t(^|[^[:alnum:]])gh[pousr]_[[:alnum:]]{20,}'
    $'token\tgithub_p[a]t_[[:alnum:]_]{20,}'
    $'token\t(^|[^[:alnum:]])s[k]-[[:alnum:]_-]{20,}'
    $'token\tAK[I]A[0-9A-Z]{16}'
    $'internal-link\tlin[e]ar\\.app'
    $'internal-link\t(^|[^[:alnum:]])T-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-'
    $'trailer\tAmp-Th[r]ead-ID'
    $'trailer\tCo-Auth[o]red-By'
    $'excluded-dataset\tLeg[a]lQA'
    $'excluded-dataset\tQu[A]LA'
    $'excluded-provider\tV[o]yage'
    $'excluded-provider\tK[a]non'
    $'excluded-provider\tIs[a]acus'
    $'publisher-id\tBWBR0[0-9]{6}'
    $'publisher-id\t\\b[0-9](19[0-9]{2}|20[0-8][0-9])[A-Z][0-9]{4}\\b'
    $'publisher-id\tEC[L]I:'
)
if [[ -n $extra ]]; then
    [[ -f $extra && -s $extra ]] || fail "$extra: no such patterns file, or it's empty"
    while IFS= read -r line || [[ -n $line ]]; do
        [[ $line == *$'\t'?* && ${line%%$'\t'*} != "" ]] || fail "$extra: a line isn't <category><TAB><regex>"
        patterns+=("$line")
    done <"$extra"
fi
for entry in "${patterns[@]}"; do
    code=0
    grep -E -e "${entry#*$'\t'}" </dev/null >/dev/null 2>&1 || code=$?
    ((code < 2)) || fail "not a valid regex for ${entry%%$'\t'*}"
done

tmp=$(mktemp -d) || fail "no temporary folder"
trap 'rm -rf "$tmp"' EXIT
git rev-list "$range" >"$tmp/revs" 2>"$tmp/err" || fail "bad revision range $range: $(head -1 "$tmp/err")"
[[ -s $tmp/revs ]] || fail "the range $range holds no commit"
mapfile -t revs <"$tmp/revs"

: >"$tmp/found"
for entry in "${patterns[@]}"; do
    category=${entry%%$'\t'*} regex=${entry#*$'\t'}
    code=0
    git grep -I -n -i -E -e "$regex" "${revs[@]}" -- >"$tmp/hits" 2>"$tmp/err" || code=$?
    ((code < 2)) || fail "git grep failed: $(head -1 "$tmp/err")"
    awk -F: -v c="$category" '{ print substr($1, 1, 7) " " $2 ":" $3 " " c }' "$tmp/hits" >>"$tmp/found" ||
        fail "awk failed"
    for rev in "${revs[@]}"; do
        git log -1 --format='%B%n%an <%ae>%n%cn <%ce>' "$rev" >"$tmp/message" 2>"$tmp/err" ||
            fail "git log failed: $(head -1 "$tmp/err")"
        code=0
        grep -n -i -E -e "$regex" "$tmp/message" >"$tmp/hits" || code=$?
        ((code < 2)) || fail "grep failed on the message of $rev"
        awk -F: -v r="${rev:0:7}" -v c="$category" '{ print r " message:" $1 " " c }' "$tmp/hits" >>"$tmp/found" ||
            fail "awk failed"
    done
done

: >"$tmp/where"
for rev in "${revs[@]}"; do
    git ls-tree -r -z --full-tree "$rev" >"$tmp/tree" 2>"$tmp/err" || fail "git ls-tree failed: $(head -1 "$tmp/err")"
    tr '\n\0' '?\n' <"$tmp/tree" >"$tmp/lines" || fail "tr failed"
    cut -f1 <"$tmp/lines" >"$tmp/modes" || fail "cut failed"
    cut -f2- <"$tmp/lines" >"$tmp/paths" || fail "cut failed"
    : >"$tmp/targets"
    n=0
    while IFS=' ' read -r mode type sha; do
        n=$((n + 1)) target=
        if [[ $mode == 120000 ]]; then
            target=$(git cat-file blob "$sha") || fail "git cat-file failed on a link in $rev"
        fi
        printf '%s\n' "${target//$'\n'/?}" >>"$tmp/targets" || fail "printf failed"
        [[ $type != blob ]] || echo "$sha ${rev:0:7} $n" >>"$tmp/where" || fail "echo failed"
    done <"$tmp/modes"
    for entry in "${patterns[@]}"; do
        category=${entry%%$'\t'*} regex=${entry#*$'\t'}
        for kind in paths targets; do
            code=0
            grep -n -i -E -e "$regex" "$tmp/$kind" >"$tmp/hits" || code=$?
            ((code < 2)) || fail "grep failed on the $kind of $rev"
            awk -F: -v r="${rev:0:7}" -v k="$kind" -v c="$category" '{
                print r " tree-entry:" $1 (k == "targets" ? " link-target " : " path ") c }' "$tmp/hits" >>"$tmp/found" ||
                fail "awk failed"
        done
    done
done
cut -d' ' -f1 "$tmp/where" | sort -u >"$tmp/blobs" || fail "sort failed"
: >"$tmp/binary"
while read -r sha; do
    size=$(git cat-file -s "$sha") || fail "git cat-file failed on $sha"
    git cat-file blob "$sha" >"$tmp/blob" || fail "git cat-file failed on $sha"
    kept=$(tr -d '\000' <"$tmp/blob" | wc -c) || fail "counting failed on $sha"
    ((size == kept)) || echo "$sha" >>"$tmp/binary" || fail "echo failed"
done <"$tmp/blobs"
awk 'NR == FNR { bin[$1]; next } $1 in bin { print $2 " tree-entry:" $3 " binary" }' "$tmp/binary" "$tmp/where" \
    >>"$tmp/found" || fail "awk failed"

sort -u -o "$tmp/found" "$tmp/found" || fail "sort failed"
cat "$tmp/found"
findings=$(wc -l <"$tmp/found") || fail "wc failed"
echo "scanned ${#revs[@]} commits against ${#patterns[@]} patterns: $findings findings"
if ((findings > 0)); then
    awk '{ print $3 }' "$tmp/found" | sort | uniq -c | sed 's/^ */  /' || fail "count failed"
    exit 1
fi
