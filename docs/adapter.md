# Run the cases on another implementation

An adapter is a program the runner starts once per call. It reads one JSON object on stdin, writes one on stdout and exits 0.

```sh
checkable-benchmark run --suite suite.json --adapter ./my-adapter --tool-name my-tool --out out
```

`checkable-benchmark adapter --engine <checkable>` is a working adapter for the engine. A test checks that it gives the same outcomes as `--engine`.

## The call

Contract `checkablelaw.benchmark-call/0.1`:

| Field | Meaning |
|---|---|
| `operation` | `install`, `lookup` or `verify-citation` |
| `store` | A folder for the adapter's own state. It may not exist yet. Each store is separate |
| `package` | Only for `install`: the Source package's folder. Don't change it |
| `request` | For `lookup`, a `checkablelaw.lookup-request/0.1`. For `verify-citation`, a citation in the VLRS 0.1.0-beta.2 shape |

`lookup` and `verify-citation` answer from the package last installed in `store`. Two calls with different stores can come at the same time.

## The reply

Contract `checkablelaw.benchmark-reply/0.1`, with one `outcome`:

| `outcome` | Other fields | When |
|---|---|---|
| `answered` | `answer`, an object | The operation gave an answer. A lookup that finds nothing is an answer too |
| `refused` | `code`, optional `detail` | The package was refused |
| `unsupported` | `code` | The implementation has no such function |
| `broken` | `detail` | It went wrong |

`code` is 1 to 80 lowercase letters, digits and underscores. `detail` goes to stderr and never into a result. Any other exit code or output counts as `broken`.

What each `answer` needs:

- `install`: `pinned_manifest`, `sha256:` and the SHA-256 of the package's `source.json`. A file that doesn't match its digest is `refused` with `digest_mismatch`. A package or store that would mix jurisdictions is `refused` with a code that contains `jurisdiction`.
- `lookup`: a `checkablelaw.lookup-response/0.1`. The runner reads `outcome`, `jurisdiction`, `language`, `edition`, `provision` with `path`, `file` and `span`, and for citations `knowledge.as_known_on`.
- `verify-citation`: `result` (`passed`, `failed` or `not_verified`) and `checks`, each `{check, status}` with status `passed`, `failed` or `not_supported`. The runner reads `edition`, `document_fingerprint`, `publisher_hash`, `span_fingerprint`, `xml_parent` and `windows_as_stated_now`. A check you leave out counts as unsupported.

`saved_answer_replay` compares the whole answer with one the engine gave. Another implementation can fail it while every other check holds.
