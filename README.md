<img src="https://raw.githubusercontent.com/checkablelaw/.github/e70cbd4dea1f3f38932dad17d643ca2498431b76/art/benchmark/header.webp" width="840" alt="Checkable Law Benchmark">

# Checkable Law Benchmark

One offline runner that asks an implementation of the [Source contract](docs/pack.md) for dated law, and checks each answer against references and hashes. It says what held. It gives no legal verdict and no Verified status.

**All benchmark Sources and legal texts are synthetic.** The Dutch and EU Sources in `fixtures/` were invented for it, and are labelled so in the files and in every result. [PROVENANCE.md](PROVENANCE.md) says where each file comes from. This is an alpha, under the Apache License 2.0.

## Quickstart

You need git, `rustup`, a C linker named `cc` (from gcc or clang) and Linux on x86_64. The runner uses the Rust standard library only, so the build fetches no crates.

```sh
git clone https://github.com/checkablelaw/benchmark
cd benchmark
rustup toolchain install --no-self-update
cargo build --release --locked --offline
target/release/checkable-benchmark run --suite suite.json \
    --recording recordings/engine-728f1f8.json --date 2026-12-22 --out out
cmp out/result.json base/synthetic.json
```

`git clone` uses the network, and so does `rustup toolchain install` when the version `rust-toolchain.toml` pins isn't installed yet. The build and the run don't. `--no-self-update` stops rustup from checking for a newer rustup, which fails offline even when the toolchain is there. The run prints a summary and exits 0: 108 checks, 72 passed, 22 refused, 9 unsupported, 3 skipped and 2 failed, both known issues. `cmp` prints nothing, since the result is byte for byte the committed base. On another system the `environment` field differs, so there `cmp` reports a difference.

`out/` then holds `result.json` (every check), `badge.json` (the counts) and `summary.md` (for a pull request). `--help` lists the other options. `scripts/check.sh` runs everything CI runs.

### Replies from a recording

The recording holds the answers of the Checkable Law engine at commit `728f1f8` to these packs. **A run on a recording tests the runner and the packs, not the engine**, and its summary says so. The engine isn't public yet.

To test an implementation live, give the runner its command line with `--engine <checkable>` and say which commit it is with `--tool-commit <sha> --tool-on-origin yes|no`. An implementation with another command line gets an adapter: [docs/adapter.md](docs/adapter.md) sets out the protocol.

A subcommand `check benchmark run` and a GitHub Action that run this same runner are being written. Neither is released yet.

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

**A known issue still counts as failed.** A pack can name one failure code of a case as known. The run then ends in `known_failures` and exits 0. Another failure in the same case exits 1. A mixed package that gives right answers fails too: it should have been refused at install. [Known failures and limits](#known-failures-and-limits) lists the known ones.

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

## Known failures and limits

The synthetic suite ends in `known_failures`. Two cases fail, each with the one code a pack names as known. They still count as failed, and any other failure exits 1:

| Code | Known as | What fails |
|---|---|---|
| `eu_answered_as_nl` | LAW-109 | A package that mixes jurisdictions answers EU text with a Dutch jurisdiction label. It should refuse the package at install |
| `nl_lost_from_store` | LAW-112 | A second install into one store replaces the first Source, so the Dutch Source stops answering |

The codes name a direction. `nl_answered_as_eu` or `eu_lost_from_store` isn't known, and fails the run.

**A known issue doesn't vouch for the rest of its case.** A case stops at its first fault, so the lookups it would have made after a known one aren't checked. Give them cases of their own when they need checking.

Other limits of this alpha:

- **Synthetic only.** The suite says how an implementation treats invented Sources. It says nothing about how much real law it holds or answers right.
- **No legal verdict.** The AI response and legal review layers have no cases. They are `not_run` and can never pass.
- **EU citations are unsupported.** VLRS has an annex for the Dutch BWB register only, so every citation check on the EU Source must come out unsupported, and fails if it passes.
- **Publisher links are skipped.** Following a publisher's URL needs the network, and the runner never uses it.
- **A recording tests the runner, not the engine.** The engine the recording comes from isn't public.
- **A base must be complete.** A base with missing checks is refused, since it can't show what it already lost.
- **Linux on x86_64 only.** macOS and other systems aren't tested, and the result names the system it ran on.
- **No timings.** The runner measures no speed, and there's no nightly or release-repeat run yet.

## More

- [Write a case pack](docs/pack.md), also for private packages.
- [Run the cases on another implementation](docs/adapter.md).
- `scripts/check.sh` is what CI runs, the history scan included. The scan is a heuristic gate: it matches patterns line by line, so a leak split across lines passes.
- `scripts/build-fixtures.sh` rebuilds the synthetic packages with system tools. `scripts/build-packs.sh <checkable>` rebuilds the packs and needs an engine as its argument, since the packs hold hashes of the engine's answers. The committed hashes were generated with the engine at `728f1f8`.

The tests marked `ignored` need the engine: `CHECKABLE_ENGINE=<checkable> cargo test -- --include-ignored`.
