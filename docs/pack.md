# Write a case pack

A pack holds package paths, references and hashes. **It never holds text**: an unknown field or a string over 200 bytes is refused.

Keep a pack about real law, and its packages, outside this repository. Give the runner a suite of your own:

```json
{
  "contract": "checkablelaw.benchmark-suite/0.1",
  "name": "private-trial",
  "version": "0.1.0",
  "packs": ["nl.json"]
}
```

Pack paths are relative to the suite, package paths to the pack. `--package <source>=<dir>` replaces a package's folder.

```json
{
  "contract": "checkablelaw.benchmark-pack/0.1",
  "name": "nl",
  "version": "0.1.0",
  "synthetic": false,
  "sources": {
    "nl": { "package": "/data/nl/package", "source_json_sha256": "<64 hex digits>" }
  },
  "cases": []
}
```

`synthetic` must be `true` exactly when the package's `source.json` says `"synthetic": true`. Two packs in a suite can share a source key only for the same package, digest and `synthetic`. An optional `notice` is for readers. Raise `version` when cases change. Keep one jurisdiction per package.

## Cases

Every case has `id`, `kind` and `title`. All but the last two kinds have `source`.

| `kind` | Other fields | Checks |
|---|---|---|
| `install` | | The package has the pinned digest, its files match, and the implementation reports the same digest |
| `dated_lookup` | `ask`, `expect` found | Outcome, jurisdiction, language, unit, edition, file bytes, span bytes |
| `missing_edition` | `ask`, `expect` `edition_not_held` | The refusal, and the edition it names |
| `absent_unit` | `ask`, `expect` `absent_in_edition` | The same |
| `outside_coverage` | `ask`, `expect` `outside_coverage` | The refusal |
| `refused_lookup` | `ask`, `expect` any other refusal | The refusal |
| `modified_bytes` | `file`, a path in the package | A changed byte is refused. A changed copy with every digest made to fit doesn't get the pinned digest |
| `wrong_edition` | `ask`, `expect` found, `other_as_of` | The other edition's bytes, with correct hashes, under the expected label: must fail |
| `saved_answer_replay` | `ask`, `answer_sha256` | The answer is the saved one |
| `citation_original` | `ask`, `expect` found | A true citation passes |
| `citation_relabelled` | and `relabel_as`, another article in that edition | The same bytes under another article: refused |
| `citation_short_span_rehashed` | `ask`, `expect` found | One byte shorter with its own hash: refused |
| `citation_short_span_old_hash` | `ask`, `expect` found | One byte shorter with the old hash: refused |
| `citation_edition_not_held` | `ask`, `cited` | Unsupported: never passed, and never a broken quote |
| `evidence_links` | `ask`, `expect` found | Answer to edition to file to digest to span. The publisher's URL is skipped, since it needs the network |
| `mixed_jurisdiction` | `into` `package`, `questions` | The install is refused with a code that contains `jurisdiction`. Once it installs the case fails, whatever the lookups say: with `answered_instead_of_refused` after a right answer |
| `mixed_jurisdiction` | `into` `store`, `questions` | The install that adds another jurisdiction is refused that way, or each jurisdiction is answered as itself |
| `simultaneous_sources` | `questions` | Sources in stores of their own answer side by side, and refuse each other's works |

- `ask`: `work`, `article`, `as_of`, and optional `paragraph`, `path` and `as_known_on`. The runner adds the package's jurisdiction.
- `expect` found: `outcome` `"found"`, `edition`, `path`, `start`, `end`, `file_sha256` and `span_sha256`.
- `expect` a refusal: `outcome`, and optional `edition`.
- `cited`: `edition`, `start`, `end`, `file_sha256`, `publisher_sha512` and `span_sha256`, all about a file the package doesn't hold.
- `questions`: two or more `{source, ask, expect}`, each to another source.
- `known_issues`, optional: `[{id, code}]`. A failure with exactly that `code` counts as known, and still as failed. In a `mixed_jurisdiction` case, text of one source under another's jurisdiction fails as `<source>_answered_as_<jurisdiction>`, such as `eu_answered_as_nl`. A store that no longer has a source fails as `<source>_lost_from_store`. The other direction, or the loss of another source, has another code, so it isn't known. A case reports its first fault only, so a known one says nothing about the lookups the case would have made after it. Give those lookups cases of their own when they need checking.

VLRS has an annex for the Dutch BWB register only. Every citation check on another register is therefore expected to be unsupported, and fails if it passes.

## References and hashes

Take them from the package with system tools, never from a run of this benchmark:

```sh
sha256sum <package>/source.json
jq '.units[] | select(.article == "1" and .paragraph == null) | {path, start, end}' <package>/<index>
sha256sum <package>/<file>
tail -c +$((start + 1)) <package>/<file> | head -c $((end - start)) | sha256sum
```

`answer_sha256` is over the engine's answer with sorted keys, no whitespace and no final newline:

```sh
checkable lookup --package <package> < request.json | jq -cS . | tr -d '\n' | sha256sum
```

A result holds editions, paths, offsets and hashes, and no text. A result about private packages still names what they hold, so treat it as private.
