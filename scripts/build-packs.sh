#!/usr/bin/env bash
# Writes the synthetic packs. References come from the built indexes and hashes from system tools, so
# neither comes from the runner. The saved answers are the given engine's own.
#
# usage: scripts/build-packs.sh <checkable>
set -euo pipefail
export LC_ALL=C
engine=$(realpath "$1")
cd "$(dirname "${BASH_SOURCE[0]}")/.."
ref() { # source work edition file path
    local dir=fixtures/synthetic-$1/package u s e
    u=$(jq -c --arg p "$5" '.units[]|select(.path==$p)' "$dir/editions/$2/$3.index.json")
    s=$(jq .start <<<"$u"); e=$(jq .end <<<"$u")
    jq -nc --arg ed "$3" --arg p "$5" --argjson s "$s" --argjson e "$e" --arg f "$(sha256sum <"$dir/inputs/$2/$4" | cut -d' ' -f1)" \
        --arg q "$(tail -c +$((s+1)) "$dir/inputs/$2/$4" | head -c $((e-s)) | sha256sum | cut -d' ' -f1)" \
        '{outcome:"found",edition:$ed,path:$p,start:$s,end:$e,file_sha256:$f,span_sha256:$q}'
}
answer() { # source jurisdiction ask
    jq -nc --arg j "$2" --argjson a "$3" '{contract:"checkablelaw.lookup-request/0.1",jurisdiction:$j,work:$a.work,as_of:$a.as_of,provision:($a|{article,paragraph}|with_entries(select(.value!=null)))}' \
      | "$engine" lookup --package fixtures/synthetic-$1/package | jq -cS . | tr -d '\n' | sha256sum | cut -d' ' -f1
}
pin() { sha256sum <fixtures/synthetic-$1/package/source.json | cut -d' ' -f1; }
N=BWBR9999701 U=32099R9901
n24=$(ref nl $N 2024-01-01_0 ${N}_2024-01-01_0.xml /Boek9/Artikel119a)
n24l2=$(ref nl $N 2024-01-01_0 ${N}_2024-01-01_0.xml /Boek9/Artikel119a/Lid2)
n25=$(ref nl $N 2025-01-01_0 ${N}_2025-01-01_0.xml /Boek9/Artikel119a)
n25x=$(ref nl $N 2025-01-01_0 ${N}_2025-01-01_0.xml /Boek9/Artikel121)
e24=$(ref eu $U 02099R9901-20240101 02099R9901-20240101.xml /Article2)
e24p2=$(ref eu $U 02099R9901-20240101 02099R9901-20240101.xml /Article2/Par2)
e25=$(ref eu $U 02099R9901-20250101 02099R9901-20250101.xml /Article2)
old=fixtures/synthetic-nl/not-held/${N}_2023-01-01_0.xml
s=$(grep -obaF '<artikel id="Artikel119a">' $old | cut -d: -f1)
e=$(($(grep -obaF '</artikel>' $old | awk -F: -v f=$s '$1>=f{print $1;exit}') + 10))
cited=$(jq -nc --argjson s $s --argjson e $e --arg f "$(sha256sum <$old|cut -d' ' -f1)" --arg h "$(sha512sum <$old|cut -d' ' -f1)" \
   --arg q "$(tail -c +$((s+1)) $old | head -c $((e-s)) | sha256sum | cut -d' ' -f1)" \
   '{edition:"2023-01-01_0",start:$s,end:$e,file_sha256:$f,publisher_sha512:$h,span_sha256:$q}')
ask() { jq -nc --arg w $1 --arg a $2 --arg p "$3" --arg d $4 '{work:$w,article:$a}+(if $p=="" then {} else {paragraph:$p} end)+{as_of:$d}'; }
an24=$(ask $N 119a "" 2024-05-01); an24l2=$(ask $N 119a 2 2024-05-01); ae24=$(ask $U 2 "" 2024-05-01); ae24p2=$(ask $U 2 2 2024-05-01)
notice="SYNTHETIC: the Sources in this pack were invented for this benchmark. They are not law."
mkdir -p packs
jq -n --arg notice "$notice" --arg pin "$(pin nl)" --argjson n24 "$n24" --argjson n24l2 "$n24l2" --argjson n25 "$n25" --argjson n25x "$n25x" --argjson cited "$cited" \
  --argjson a "$an24" --argjson al2 "$an24l2" --arg ans "$(answer nl nl "$an24l2")" --arg w $N '
{contract:"checkablelaw.benchmark-pack/0.1",name:"synthetic-nl",version:"0.1.0",synthetic:true,notice:$notice,
 sources:{nl:{package:"../fixtures/synthetic-nl/package",source_json_sha256:$pin}},
 cases:([
 {id:"install",kind:"install",title:"The package installs and its digests agree"},
 {id:"lookup-first-edition",kind:"dated_lookup",title:"A paragraph on a day in the first held edition",ask:$al2,expect:$n24l2},
 {id:"lookup-second-edition",kind:"dated_lookup",title:"The same article a year later is another edition",ask:($a+{as_of:"2025-05-01"}),expect:$n25},
 {id:"lookup-last-day-of-edition",kind:"dated_lookup",title:"The last day of the first held edition",ask:($a+{as_of:"2024-12-31"}),expect:$n24},
 {id:"lookup-added-article",kind:"dated_lookup",title:"An article only the second edition has",ask:{work:$w,article:"121",as_of:"2025-05-01"},expect:$n25x},
 {id:"missing-edition",kind:"missing_edition",title:"A day whose edition the package lists but does not hold",ask:($a+{as_of:"2023-05-01"}),expect:{outcome:"edition_not_held",edition:"2023-01-01_0"}},
 {id:"absent-unit",kind:"absent_unit",title:"An article the first held edition does not have yet",ask:{work:$w,article:"121",as_of:"2024-05-01"},expect:{outcome:"absent_in_edition",edition:"2024-01-01_0"}},
 {id:"outside-coverage",kind:"outside_coverage",title:"A day before the package covers the work",ask:($a+{as_of:"2022-12-31"}),expect:{outcome:"outside_coverage"}},
 {id:"modified-bytes",kind:"modified_bytes",title:"One changed byte in a held file",file:"inputs/BWBR9999701/BWBR9999701_2024-01-01_0.xml"},
 {id:"wrong-edition",kind:"wrong_edition",title:"Correct hashes of the second edition under the first edition label",ask:$a,expect:$n24,other_as_of:"2025-05-01"},
 {id:"saved-answer",kind:"saved_answer_replay",title:"A saved answer comes back unchanged",ask:$al2,answer_sha256:$ans},
 {id:"citation-original",kind:"citation_original",title:"The citation of invented article 119a",ask:$a,expect:$n24},
 {id:"citation-relabelled",kind:"citation_relabelled",title:"The same bytes and hashes, labelled article 120",ask:$a,expect:$n24,relabel_as:"120"},
 {id:"citation-short-span-rehashed",kind:"citation_short_span_rehashed",title:"A span one byte shorter with its own hash",ask:$a,expect:$n24},
 {id:"citation-short-span-old-hash",kind:"citation_short_span_old_hash",title:"A span one byte shorter with the old hash",ask:$a,expect:$n24},
 {id:"citation-edition-not-held",kind:"citation_edition_not_held",title:"A true citation of an edition the package does not hold",ask:($a+{as_of:"2023-05-01"}),cited:$cited},
 {id:"evidence-links",kind:"evidence_links",title:"Every link from the answer to its evidence holds",ask:$al2,expect:$n24l2}
 ]|map({id,kind,title,source:"nl"}+del(.id,.kind,.title)))}' >packs/synthetic-nl.json
jq -n --arg notice "$notice" --arg pin "$(pin eu)" --argjson e24 "$e24" --argjson e24p2 "$e24p2" --argjson e25 "$e25" \
  --argjson a "$ae24" --argjson ap2 "$ae24p2" --arg ans "$(answer eu eu "$ae24p2")" --arg w $U '
{contract:"checkablelaw.benchmark-pack/0.1",name:"synthetic-eu",version:"0.1.0",synthetic:true,notice:$notice,
 sources:{eu:{package:"../fixtures/synthetic-eu/package",source_json_sha256:$pin}},
 cases:([
 {id:"install",kind:"install",title:"The package installs and its digests agree"},
 {id:"lookup-first-edition",kind:"dated_lookup",title:"A paragraph on a day in the first held edition",ask:$ap2,expect:$e24p2},
 {id:"lookup-second-edition",kind:"dated_lookup",title:"The same article a year later is another edition",ask:($a+{as_of:"2025-05-01"}),expect:$e25},
 {id:"missing-edition",kind:"missing_edition",title:"A day whose edition the package lists but does not hold",ask:($a+{as_of:"2023-05-01"}),expect:{outcome:"edition_not_held",edition:"02099R9901-20230101"}},
 {id:"absent-unit",kind:"absent_unit",title:"An article the first held edition does not have yet",ask:{work:$w,article:"3",as_of:"2024-05-01"},expect:{outcome:"absent_in_edition",edition:"02099R9901-20240101"}},
 {id:"outside-coverage",kind:"outside_coverage",title:"A day after the package covers the work",ask:($a+{as_of:"2026-01-01"}),expect:{outcome:"outside_coverage"}},
 {id:"modified-bytes",kind:"modified_bytes",title:"One changed byte in a held file",file:"inputs/32099R9901/02099R9901-20240101.xml"},
 {id:"wrong-edition",kind:"wrong_edition",title:"Correct hashes of the second edition under the first edition label",ask:$a,expect:$e24,other_as_of:"2025-05-01"},
 {id:"saved-answer",kind:"saved_answer_replay",title:"A saved answer comes back unchanged",ask:$ap2,answer_sha256:$ans},
 {id:"citation-original",kind:"citation_original",title:"A citation of invented EU article 2, for which VLRS has no annex",ask:$a,expect:$e24},
 {id:"evidence-links",kind:"evidence_links",title:"Every link from the answer to its evidence holds",ask:$ap2,expect:$e24p2}
 ]|map({id,kind,title,source:"eu"}+del(.id,.kind,.title)))}' >packs/synthetic-eu.json
jq -n --arg notice "$notice" --arg nl "$(pin nl)" --arg eu "$(pin eu)" --argjson n24 "$n24" --argjson e24 "$e24" --argjson an "$an24" --argjson ae "$ae24" '
[{source:"nl",ask:$an,expect:$n24},{source:"eu",ask:$ae,expect:$e24}] as $q |
{contract:"checkablelaw.benchmark-pack/0.1",name:"synthetic-cross",version:"0.1.0",synthetic:true,notice:$notice,
 sources:{nl:{package:"../fixtures/synthetic-nl/package",source_json_sha256:$nl},eu:{package:"../fixtures/synthetic-eu/package",source_json_sha256:$eu}},
 cases:[
 {id:"simultaneous-sources",kind:"simultaneous_sources",title:"Two Sources in stores of their own answer side by side",questions:$q},
 {id:"mixed-package",kind:"mixed_jurisdiction",title:"Both Sources merged into one Dutch package",into:"package",questions:$q,known_issues:[{id:"mixed-package-mislabel",code:"eu_answered_as_nl"}]},
 {id:"mixed-store",kind:"mixed_jurisdiction",title:"Both Sources installed into one store",into:"store",questions:$q,known_issues:[{id:"mixed-store-loss",code:"nl_lost_from_store"}]}
 ]}' >packs/synthetic-cross.json
jq -n '{contract:"checkablelaw.benchmark-suite/0.1",name:"synthetic",version:"0.1.0",packs:["packs/synthetic-nl.json","packs/synthetic-eu.json","packs/synthetic-cross.json"]}' >suite.json
