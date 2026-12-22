#!/usr/bin/env bash
# Tests scripts/scan-history.sh on throwaway repositories: each plants one leak in a file, a commit
# message, a file name, a link or a binary, and must exit 1; a clean one exits 0; bad input exits 2.
# The leaks are put together at run time, so this file never holds one. They follow the format of
# real ones but hold no real private resource, account or thread reference.
#
# usage: scripts/test-scan-history.sh
set -euo pipefail
scan=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/scan-history.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failures=0

repo() {
    local dir=$tmp/$1
    git init -q -b main "$dir"
    git -C "$dir" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m "Start"
    echo "$dir"
}
commit() { # dir message [file content]
    local dir=$1 message=$2
    if [[ $# -gt 2 ]]; then
        printf '%s\n' "$4" >"$dir/$3"
        git -C "$dir" add -- "$3"
    fi
    git -C "$dir" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m "$message"
}
expect() { # name code dir [args]
    local name=$1 want=$2 dir=$3 got=0
    shift 3
    (cd "$dir" && "$scan" "$@") >"$tmp/$name.out" 2>&1 || got=$?
    if [[ $got == "$want" ]]; then
        echo "ok   $name exit $got"
    else
        echo "FAIL $name exit $got, want $want"
        sed 's/^/     /' "$tmp/$name.out"
        failures=$((failures + 1))
    fi
}

clean=$(repo clean)
commit "$clean" "Add a synthetic act" act.xml 'SYNTHETIC BWBR9999701 32099R9901 under https://example.invalid/
public 172.32.0.1 192.169.0.1 11.0.0.1 2001:db8::1 fe7f::1 fe00:1::2 version 1.10.0.1 path std::io'
expect clean 0 "$clean"

t=tmp h=home u=Users
leaks=(
    "local-tmp|/$t/run/out.json"
    "local-home|/$h/someone/repo"
    "local-users|/$u/someone/repo"
    "local-agent|.am""p/in/file"
    "thread-host|https://amp""code.com/x"
    "thread-id|T-0123abcd""-4567-89ab-cdef-0123456789ab"
    "tracker|https://lin""ear.app/team/issue/X-1"
    "trailer|Amp-Thread""-ID: x"
    "coauthor|Co-Authored""-By: x"
    "dataset-a|Legal""QA-NL"
    "dataset-b|Qu""ALA-NL"
    "provider-a|Voy""age"
    "provider-b|Kan""on"
    "provider-c|Isa""acus"
    "bwb-id|BWBR0""999999"
    "celex-id|3199""9L9998"
    "ecli|EC""LI:XX:ZZZZ:2099:1"
    "local-tilde|~""/private/notes"
    "local-encoded|%2""F$h%2Fme%2Frepo"
    "host-internal|https://build.inter""nal/x"
    "host-corp|https://wiki.co""rp/x"
    "host-local|http://printer.lo""cal:8080/"
    "host-portal|https://x.on""amp.example/"
    "token-github|gh""p_0123456789abcdefghijABCDEFGHIJ012345"
    "token-github-pat|github""_pat_0123456789abcdefghij_ABCDEFGHIJ"
    "token-secret-key|s""k-0123456789abcdefghijABCD"
    "token-aws|AK""IA0123456789ABCDEF"
    "ip-10|http://1""0.12.0.5:8080/"
    "ip-172|http://17""2.20.1.9/"
    "ip-192|http://19""2.168.1.20/"
    "ip-loopback|http://12""7.0.0.1:3000/"
    "ip6-loopback|http://[:"":1]:3000/"
    "ip6-link-local|fe""80::1%eth0"
    "ip6-unique-fc|fc""00:1234::1"
    "ip6-unique-fd|fd""12:3456::1"
)
for leak in "${leaks[@]}"; do
    name=${leak%%|*} text=${leak#*|}
    dir=$(repo "file-$name")
    commit "$dir" "Add a note" note.txt "$text"
    commit "$dir" "Remove it later" note.txt ""
    expect "in-history-$name" 1 "$dir"
    dir=$(repo "message-$name")
    commit "$dir" "Add a note, $text"
    expect "in-message-$name" 1 "$dir"
done

binary=$(repo binary)
printf '\0\1\2' >"$binary/blob.bin"
git -C "$binary" add blob.bin
commit "$binary" "Add a blob"
expect binary 1 "$binary"

late=$(repo late-nul)
{ head -c 8300 /dev/zero | tr '\0' a; printf '\0'; } >"$late/late.txt"
git -C "$late" add late.txt
commit "$late" "Add a file that turns binary late"
expect late-nul 1 "$late"

named=$(repo named)
commit "$named" "Add a file whose name is the leak" "lin""ear.app" "nothing here"
expect leak-in-path 1 "$named"

link=$(repo symlink)
ln -s "/$h/me" "$link/link"
git -C "$link" add link
commit "$link" "Add a link"
expect symlink 1 "$link"

extra=$(repo extra)
commit "$extra" "Add a pin" pin.txt "pin 0f1e2d3c4b5a"
printf 'private-pin\t0f1e2d3c4b5a\n' >"$tmp/extra.tsv"
expect extra-pattern 1 "$extra" --patterns "$tmp/extra.tsv"
expect extra-clean 0 "$clean" --patterns "$tmp/extra.tsv"
expect missing-patterns 2 "$clean" --patterns "$tmp/absent.tsv"
: >"$tmp/empty.tsv"
expect empty-patterns 2 "$clean" --patterns "$tmp/empty.tsv"
expect bad-range 2 "$clean" no-such-rev..HEAD
expect not-a-repo 2 "$tmp"

if ((failures)); then
    echo "$failures scan tests failed"
    exit 1
fi
echo "every scan test passed"
