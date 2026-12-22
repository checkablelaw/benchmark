#!/usr/bin/env bash
# Builds the synthetic Source packages from the XML in fixtures/*/input, with system tools only, so
# their sizes, digests and byte offsets don't come from the runner they test.
#
# usage: scripts/build-fixtures.sh [<out-dir>]   (default: fixtures, which it rewrites)
set -euo pipefail
export LC_ALL=C
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
out=${1:-$root/fixtures}

# The byte offset just past the first <close> at or after <from>, or of the first <open>.
offset() { # file fixed-string from
    grep -obaF -- "$2" "$1" | awk -F: -v from="$3" '$1 >= from { print $1; exit }'
}

unit() { # file open close-tag article paragraph path parents-json
    local start end
    start=$(offset "$1" "$2" 0)
    end=$(($(offset "$1" "$3" "$start") + ${#3}))
    jq -n --arg a "$4" --arg p "$5" --arg path "$6" --argjson parents "$7" --argjson s "$start" --argjson e "$end" \
        '{article: $a, paragraph: (if $p == "" then null else $p end), repealed: false, path: $path, parents: $parents, start: $s, end: $e}'
}

index() { # work edition file < units
    jq -s --arg w "$1" --arg e "$2" --arg f "$3" \
        '{format: "source-nl-bwb/index@1", work: $w, expression: $e, file: $f, complete: true, units: .}'
}

held() { # package work edition from until registered
    local file="inputs/$2/$7"
    jq -n --arg e "$3" --arg from "$4" --arg until "$5" --arg r "$6" --arg f "$file" \
        --argjson size "$(stat -c %s "$1/$file")" --arg sha "$(sha512sum "$1/$file" | cut -d' ' -f1)" \
        --arg i "editions/$2/$3.index.json" \
        '{edition: $e, publication_status: "consolidation", in_force: {from: $from, until: $until}, shown: {from: $from},
          registered_at: $r, held: true, file: {path: $f, size: $size, publisher_sha512: $sha}, reading: "indexed", index: $i}'
}

not_held() { # edition from until registered
    jq -n --arg e "$1" --arg from "$2" --arg until "$3" --arg r "$4" \
        '{edition: $e, publication_status: "consolidation", in_force: {from: $from, until: $until}, shown: {from: $from},
          registered_at: $r, held: false}'
}

finish() { # package name jurisdiction language register work title < editions
    local files
    files=$(cd "$1" && find . -type f ! -name source.json -printf '%P\n' | sort | while read -r path; do
        jq -n --arg p "$path" --argjson s "$(stat -c %s "$path")" --arg h "$(sha256sum "$path" | cut -d' ' -f1)" \
            '{path: $p, size: $s, sha256: $h}'
    done | jq -s .)
    jq -s --arg n "$2" --arg j "$3" --arg l "$4" --arg r "$5" --arg w "$6" --arg t "$7" --argjson files "$files" '
        {contract: "checkablelaw.source-manifest/0.1", synthetic: true, package: {name: $n, version: "0.1.0"},
         jurisdiction: $j, language: $l, register: $r,
         rights: {retain: "permitted", redistribute: "permitted", attribution: "permitted"},
         works: [{work: $w, title: $t,
           publisher_manifest: {path: "inputs/\($w)/manifest.xml", url: "https://example.invalid/synthetic/\($w)/manifest.xml",
             generated_at: "2026-12-01T04:00:00+01:00", retrieved: "2026-12-02"},
           coverage: {from: "2023-01-01", until: "2025-12-31"}, editions: .}],
         files: $files}' >"$1/source.json.tmp"
    mv "$1/source.json.tmp" "$1/source.json"
}

prepare() { # fixture work: an empty package with the inputs, a synthetic publisher manifest and a notice
    package=$out/$1/package
    rm -rf "$package"
    mkdir -p "$package/inputs/$2" "$package/editions/$2"
    cp "$root/fixtures/$1/input/"*.xml "$package/inputs/$2/"
    echo "<!-- SYNTHETIC --><manifest work=\"$2\"/>" >"$package/inputs/$2/manifest.xml"
    echo "SYNTHETIC: every file in this package was invented for the Checkable Law benchmark. It is not law." \
        >"$package/inputs/PROVENANCE.md"
}

work=BWBR9999701
prepare synthetic-nl $work
for edition in 2024-01-01_0 2025-01-01_0; do
    file=$package/inputs/$work/${work}_$edition.xml
    {
        for a in 1 119a 120 121; do
            grep -qF "<artikel id=\"Artikel$a\">" "$file" || continue
            unit "$file" "<artikel id=\"Artikel$a\">" "</artikel>" $a "" "/Boek9/Artikel$a" '["Boek9"]'
            [[ $a == 119a ]] || continue
            for p in 1 2; do
                unit "$file" "<lid id=\"Artikel$a-Lid$p\">" "</lid>" $a $p "/Boek9/Artikel$a/Lid$p" "[\"Boek9\",\"Artikel$a\"]"
            done
        done
    } | index $work $edition ${work}_$edition.xml >"$package/editions/$work/$edition.index.json"
done
{
    not_held 2023-01-01_0 2023-01-01 2023-12-31 2023-01-01T07:00:00+01:00
    held "$package" $work 2024-01-01_0 2024-01-01 2024-12-31 2024-01-01T07:00:00+01:00 ${work}_2024-01-01_0.xml
    held "$package" $work 2025-01-01_0 2025-01-01 2025-12-31 2025-01-01T07:00:00+01:00 ${work}_2025-01-01_0.xml
} | finish "$package" synthetic-nl-bwb-style nl nl BWB $work "Synthetische proefwet, geen recht"

work=32099R9901
prepare synthetic-eu $work
for day in 20240101 20250101; do
    edition=02099R9901-$day
    file=$package/inputs/$work/$edition.xml
    {
        for a in 1 2 3; do
            grep -qF "<article id=\"Article$a\">" "$file" || continue
            unit "$file" "<article id=\"Article$a\">" "</article>" $a "" "/Article$a" '[]'
            [[ $a == 2 ]] || continue
            for p in 1 2; do
                unit "$file" "<parag id=\"Article$a-Par$p\">" "</parag>" $a $p "/Article$a/Par$p" "[\"Article$a\"]"
            done
        done
    } | index $work $edition $edition.xml >"$package/editions/$work/$edition.index.json"
done
{
    not_held 02099R9901-20230101 2023-01-01 2023-12-31 2023-01-01T07:00:00+01:00
    held "$package" $work 02099R9901-20240101 2024-01-01 2024-12-31 2024-01-01T07:00:00+01:00 02099R9901-20240101.xml
    held "$package" $work 02099R9901-20250101 2025-01-01 2025-12-31 2025-01-01T07:00:00+01:00 02099R9901-20250101.xml
} | finish "$package" synthetic-eu-cellar-style eu en CELLAR $work "Synthetic test act, not law"
