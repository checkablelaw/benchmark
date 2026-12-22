# Checkable Law benchmark

One offline runner that asks an implementation of the [Source contract](docs/pack.md) for dated law, and checks each answer against references and hashes. It says what held. It gives no legal verdict and no Verified status.

**Everything in this repository is synthetic.** The Dutch and EU Sources in `fixtures/` were invented for it, and are labelled so in the files and in every result.

## Run it

It needs the Rust version in `rust-toolchain.toml` and nothing else: the runner uses the standard library only.

```sh
cargo build --release --locked --offline
target/release/checkable-benchmark run --suite suite.json --engine <checkable> \
    --tool-commit <sha> --tool-on-origin no --out out
```

`--engine` takes the engine's `checkable` command. Without an engine, use `--recording recordings/engine-728f1f8.json`: replies the engine gave earlier. **A run on a recording tests the runner and the packs, not the engine**, and its summary says so.

`out/` then holds `result.json` (every check), `badge.json` (the counts) and `summary.md` (for a pull request). `--help` lists the other options. The same runner is behind `check benchmark run` and the GitHub Action in `checkablelaw/actions`.

| Exit code | Meaning |
|---|---|
| 0 | Nothing failed but known issues, at least one check held, nothing is missing, and the base holds |
| 1 | A check failed or is missing, nothing held, or the base doesn't hold |
| 2 | The run couldn't be done |

## Read a result

Each case makes several checks, and each check has one outcome:

| Outcome | In the counts | Meaning |
|---|---|---|
| `success` | `passed` | The answer is the expected one |
| `expected_refusal` | `refused` | The implementation refused what it should refuse, for the right reason |
| `unsupported` | `unsupported` | It has no such function, or can't judge this. Never a pass |
| `skipped` | `skipped` | This run can't check it, such as a link that needs the network. Never a pass |
| `failed` | `failed` | Anything else, a crash included |

A check that gave no outcome, because its package isn't there or because only the base has it, is `missing` and fails the run.

Checks are counted per layer: Source conformance, engine retrieval, exact quotes and editions. AI response and legal review have no cases, so they are always `not_run`.

Citation cases also count three observations apart, in `citation_dimensions`: `text_integrity` (the hashes), `article_identity` (whether the bytes are the article the citation names) and `version_support` (whether the checker holds that edition). A checker that reads bytes only passes a relabelled article on the first and fails on the second.

**A known issue still counts as failed.** A pack can name one failure code of a case as known: LAW-109 when a package that mixes jurisdictions answers EU law with a Dutch jurisdiction label, LAW-112 when a second install in a store drops the first Source. The run then ends in `known_failures` and exits 0. Another failure in the same case exits 1. A mixed package that gives right answers is one: it should have been refused at install. A known issue doesn't vouch for the rest of its case: the case stops at its first fault.

Two runs on the same inputs give the same bytes, apart from `date`. `--date` fixes that too. The result also pins the suite and pack versions, each Source's digest and language, the tool's commit and program digest, and the environment.

## Compare with a base

```sh
checkable-benchmark run ... --base base.json --base-sha256 <hex> [--source nl]
```

The base is an earlier `result.json` without missing checks: another one is refused with exit code 2, since it can't show what it already lost. The comparison goes check by check, so a gain never pays for a loss. It fails when:

- a check that held no longer does, also when it became unsupported or skipped;
- a check now fails that didn't before;
- a check is gone, whatever the suite now says;
- a check has the same id over a case that asks something else.

The `conclusion` is then `worse_than_base`, whatever else the run found. A check that's gone counts as `missing`, in the layer and citation dimension it had in the base, so `total` doesn't shrink.

To retire or change a case, change the base in the same pull request, where a reviewer sees it. A Source with another digest than in the base is named and doesn't fail by itself.

## More

- [Write a case pack](docs/pack.md), also for private packages.
- [Run the cases on another implementation](docs/adapter.md).
- `scripts/check.sh` is what CI runs. `scripts/build-fixtures.sh` and `scripts/build-packs.sh` rebuild the synthetic data with system tools.

The tests marked `ignored` need the engine: `CHECKABLE_ENGINE=<checkable> cargo test -- --include-ignored`.
