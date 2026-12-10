# yrepo — repository instructions

`yrepo` is a library crate that parses + resolves YANG (`*.yang`). Public
surface: `Repository` (`upsert` / `upsert_many_files` / `remove` / `compile`)
and the `Library` snapshot.

## Build & test

- Test **both** feature modes: `cargo test` and `cargo test --features parallel`.
- **The hand-written scanner + recursive-descent parser (D21) is the only
  parser.** `tree-sitter` and `tree-sitter-yang` are no longer dependencies;
  `src/hand/lexer.rs` scans and `src/hand/parser.rs` builds the `ParsedDoc`
  (statement tree + comments + raw tokens + parse errors) from the same scan.
  A/B parity against the grammar was recorded before removal: 19 fixtures and
  935 parse-clean corpus files matched on kind / argument / `span()` / children
  and on the token stream, and the language server's highlight baseline reports
  zero uncovered words (six previously invisible words now highlighted). History
  and the gate's normalization rules: `netconf-language-server/docs/parser-recovery-feasibility.md` §7.
- `Repository::set_text_light(true)` opts into memory-light parsing
  (description/reference/organization/contact dropped from the Statement tree
  and their quoted runs from tokens; schema semantics unchanged) —
  `027_text_light.rs`.
- Keep `cargo fmt` clean and run clippy STRICTLY:
  `cargo +stable clippy --all-targets --all-features -- -D warnings`.
- The `parallel` cargo feature gates rayon (bulk file ingest via
  `upsert_many_files`, per-module compile phases). Off by default to keep the
  published dependency tree lean.

## Dev/audit tools live in `examples/`

`examples/tokens.rs` prints the raw token stream (kind, byte range, text) of
one or more files — the first thing to run when a highlight, format or fold
result needs explaining.
`examples/statements.rs` prints the statement tree (keyword + logical argument)
and `examples/schema.rs` the compiled, expanded schema tree (kind/name/base
type/keys); both use `scripts/pyang`'s dump formats. `scripts/pyang/README.md`
explains the independent pyang cross-check and records its results (826 files,
zero statement-tree differences; 145 modules, zero schema-tree content
differences at the time of writing), including the three bugs it found.
`examples/schema --shuffle <seed>` randomizes the upsert order: the dump must not
change (determinism; `tests/049_schema_order_independent.rs` pins it).
`examples/{inspect,probe,perf}.rs` are yrepo-only tools. Build and run them
**with the `parallel` feature** for representative numbers:

```text
cargo build --release --features parallel --examples
target/release/examples/inspect <dir>          # whole-tree diagnostic histogram
target/release/examples/probe <file…>          # per-file diagnostics + context
target/release/examples/perf [--repeat N] [--csv f.csv] <dir…>  # time + CPU + RSS
```

`examples/memstep.rs` is the stepwise NON-parallel memory probe: upserts one
file at a time, logs RSS/VmHWM every `--log-every` files with optional
`--sleep-ms` waterline observation and periodic `--compile-every` compiles,
`--start-at`/`--stop-at` bounds, logs also appended to `$MEMSTEP_LOG` (durable
"last words" when probing the memory edge). Build without `--features
parallel` for a single-threaded ingest path.
`examples/catmem.rs` measures CATALOG-only retention (`Catalog::scan`, header
fields only, transient parse) with interval RSS/VmHWM logs — the retention
model for serving very large trees.
`examples/closure.rs` parses+compiles only the closure (imports + includes)
of N root modules over a `CatalogIndex` via `yrepo::build_closure_repository`
— the serving-by-closure API (RSS/time logs, optional `--text-light`).
`examples/serveperf.rs` measures the serving pipeline standalone: parallel
batch catalog scan (`CatalogIndex::scan_many_files`) over a whole tree, then
materialize + compile the open closure of N roots (`build_closure_repository`,
text-light ON) — two-phase wall/RSS/VmHWM logs, `--limit K` for stepwise scale
curves, `--root-name` for a specific real module.
`examples/memcomp.rs` is the non-parallel retention DECOMPOSITION tool: after
sequentially ingesting a tree it totals statements, owned argument-string
bytes, token-string bytes and comments per document, for estimating string
duplication vs whole-source retention (rope-range redesign decisions).

## Bench baseline

Corpus: an explicit input — the workflow never assumes where it lives. Pass
`--corpus DIR` to `scripts/audit.sh` or set `YANG_CORPUS` (see the workspace
root `AGENTS.md` for the machine-local example). Numbers below are from the
hand parser (D21), release build, sequential and `--features parallel`
(2026-12-09), on the local 629-file corpus
(`netconf-tech-stack/.cache/repos`):

| tool | result |
| --- | --- |
| `inspect` | 0.043 s; **435** diagnostics (300 errors / 135 warnings) — top: deviation-target-not-found 193, duplicate-module 135 (warnings), augment-target-not-found 72, parse-error 24, unresolved-prefix 3, unresolved-typedef 3, unresolved-grouping 2; **0** whole-file collapses, **0** parse diagnostics longer than 200 B |
| `perf` | sequential: 3 runs in 0.145 s (≈0.048 s/run), CPU 0.140 s, peak RSS ~60 MB; `--features parallel`: 3 runs in 0.056 s (≈0.019 s/run), CPU 0.240 s, peak RSS ~70 MB — same 3.3 MB corpus, release build |

Treat these as a regression guard: if parse/compile/retention changes move time
or RSS significantly, re-check with `perf` and keep the CSV. The 2026-09-06
YangModels numbers (2143 files, ~0.45–0.6 s, ~721 MB peak) predate the flip and
were dominated by tree-sitter CST retention, which no longer exists.

## Conventions

- Diagnostics: dangling `leafref` absolute `path` expressions are flagged
  (predicates stripped segment-wise, prefixes resolved via the origin module;
  reported once per authored site; relative paths are instance-context
  dependent (a grouping instantiated at different depths makes the arena
  parent chain diverge from authored intent), so validation never guesses
  them — the leafref engine resolves them from a concrete instance when
  available — `025_leafref_path.rs`).
- Diagnostics: duplicate sibling node names are flagged only for the
  record's OWN module and same physical file (authoring mistakes); cross-module
  augment collisions and multi-revision merge duplicates are not reported
  (`024_duplicate_nodes.rs`).
- Diagnostics: files whose first non-whitespace char is `<` (HTML/XML mislabeled
  `*.yang`) are reported once as `not-a-yang-document` — their meaningless
  whole-file `parse-error` is suppressed (regression test `016_html_not_yang.rs`).
  Duplicate modules with the same (name, revision) are reported as **warnings**
  (visible, non-blocking — the later copy is ignored); among equal copies a
  parse-clean copy wins over a broken one (`017_duplicate_prefers_clean.rs`);
  modules with different revisions coexist. `inspect` prints `errors:` /
  `warnings:` counts and a `whole-file parse collapses:` count (parse-error
  covering >=95% of a document — the PHASE 0 error-localization metric) in
  addition to the by-code histogram.
- Report user-content problems as **diagnostics**, never `Err`.
- Versioning: public-API changes → bump version + CHANGELOG. A change is only
  "breaking" if it affects something that actually shipped in a published
  version (never-released APIs can be dropped freely).
- **Publishing is CI-owned; the agent never runs `cargo publish`.** Cut a
  release by bumping the version + CHANGELOG and committing, then pushing a
  `v*` tag: `.github/workflows/cargo-publish.yml` publishes to crates.io and
  `github-release.yml` creates the GitHub release. The agent may create the
  local tag; the human pushes it. `cargo publish --dry-run` is for validation
  only.
- YANG parser behavior changes belong in `src/hand/`: `lexer.rs` (scan) and
  `parser.rs` (statement tree, tokens, comments, recovery). `tree-sitter-yang`
  is a separate published grammar for its own query consumers; `yrepo` no
  longer depends on it, and the dependency must not come back.
- Name-based (prefixed) references — unversioned imports, typedef/identity
  bases, prefixed `type` refs — resolve to the HIGHEST revision of a module
  (canonical-latest); an import pinned with `revision-date` resolves to that
  exact revision first. Each revision keeps its own symbol table. Internal
  (unprefixed) references resolve against the owning module instance's OWN
  table only — a non-canonical revision is validated on its own terms and
  never sees another revision's typedefs/identities (`021_typedef_own_revision.rs`,
  `023_identity_own_revision.rs`).
  Augment/deviation target paths are resolved from the DECLARING instance's
  prefix map and import pins, so a pinned import augments the pinned
  revision's tree (`022_augment_pinned_revision.rs`).
- Sync README / CHANGELOG / docs/architecture.md whenever behavior or the API
  changes.
- Historical grammar edge cases (bare symbol arguments, `enum n+1`, `default
  00:00:15.0`, `max-elements unbounded`, concatenated `key`/`unique` and
  `range`/`length`) are now covered by the hand parser and their regression
  tests (`tests/038`–`tests/048`), plus the parser's own fixture corpus in
  `src/hand/parser.rs`. Residual corpus parse-errors (~24 on the local corpus)
  are overwhelmingly corrupted extraction text in
  `experimental/ietf-extracted-YANG-modules`, not grammar gaps; see the
  `issue-hunter` skill.

## Workflow skills

- `issue-hunter` — audit/report over a YANG tree; ground every claim in a run
  of `examples/{inspect,probe,perf}` or `scripts/audit.sh`.
- `audit-and-fix` — the full audit → categorize → fix → re-audit loop;
  `scripts/audit.sh [--corpus DIR]` is the deterministic runner
  (report at `target/audit/report.txt`, delta in `target/audit/prev.txt`).
