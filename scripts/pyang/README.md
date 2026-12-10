# pyang cross-check

`pyang` is the reference YANG implementation, so it is the independent oracle
for `yrepo`. Two levels are compared:

- **statement trees** — the parsed document (keyword + logical argument), which
  catches parser and string-folding mistakes;
- **schema trees** — the compiled, expanded model (data nodes, resolved base
  types, list keys), which catches resolver and expansion mistakes.

The former tree-sitter A/B gate compared two `yrepo` implementations that shared
the argument reader, so it could not catch a folding bug (both sides agreed on a
wrong value). pyang can.

## Setup

```bash
python3 -m venv .venv
.venv/bin/pip install pyang
```

## Statement trees

```bash
find <corpus> -name '*.yang' | sort > files.txt
.venv/bin/python scripts/pyang/dump.py $(cat files.txt) > pyang.txt
cargo run --release --quiet --example statements -- $(cat files.txt) > yrepo.txt
.venv/bin/python scripts/pyang/compare.py pyang.txt yrepo.txt
```

`dump.py` prints, per file, `BEGIN path`, one `depth<TAB>keyword<TAB>arg` line
per statement (argument = pyang's logical value), and `END`; a file pyang
rejects prints `ERROR<TAB>path<TAB>reason`. The `statements` example prints the
same format, so the dumps diff directly.

## Schema trees

```bash
.venv/bin/python scripts/pyang/schema_dump.py --dir <corpus> > pyang-schema.txt
cargo run --release --quiet --example schema -- <corpus> > yrepo-schema.txt
.venv/bin/python scripts/pyang/compare_schema.py pyang-schema.txt yrepo-schema.txt
```

Both sides load **the whole corpus** (pyang: one context, `--dir`; yrepo: one
`Repository`) and then print every module's expanded tree:

```text
MODULE<TAB><name><TAB><revision|->
depth<TAB>kind<TAB>name<TAB>base-type<TAB>keys
```

`base-type` follows the typedef chain to its RFC 7950 builtin (pyang's
`i_type.name`); `keys` lists a list's key leaf names.

`compare_schema.py` is **order-insensitive**: nodes are keyed by their path, and
the kind/type/keys must match. Sibling order is reported separately as
`ORDER-ONLY` because YANG does not define it for nodes contributed by different
augments or by submodules — `submod-parent` is the standing example (pyang puts
the submodule's leaf first, yrepo puts the parent's own nodes first). Both are
valid. A module with only order differences does not fail the comparison.

Type differences where the yrepo side still carries a prefix (or is empty) mean
the typedef's module was not in the loaded set: the corpus is not a complete
closure, so yrepo can only report the written name. Those nodes are counted as
`unresolved`, not as mismatches.

## Reading the result

- `trees differ: 0` / `content differences: 0` on files both sides accept is
  the pass condition.
- `PYANG-ONLY` (pyang accepts, yrepo does not) is a yrepo bug.
- `YREPO-ONLY` (pyang rejects, yrepo recovers) is the designed difference:
  bounded recovery keeps the module and reports local `parse-error`
  diagnostics. pyang's reason is printed; confirm it is a content problem
  before accepting it.

## Bugs the cross-check found

1. **Multi-line double-quoted folding** (statement trees). The argument reader
   kept the indentation of continuation lines, so every multi-line
   `description`/`contact`/`reference` carried extra spaces. Folding now follows
   RFC 7950 §6.1.3 and pyang's rules; `src/syntax.rs` has a test per case.
2. **Top-level `uses` was dropped** (schema trees). Modules that put a
   `uses <local-grouping>;` at module level — the openconfig pattern — compiled
   to an **empty** schema tree, even when the import that failed to resolve was
   irrelevant to the grouping. The module body now goes through the same
   expansion as any other body, so `uses` instantiates at the top level too.
3. **Upsert order changed the compiled tree** (schema trees). `openconfig`
   modules were not the cause: two copies of the same `(name, revision)`
   module can carry different content, and the winner was whichever copy was
   loaded first, so a shuffled load order (or a batched read that observes a
   different order) produced a different tree. Selection is now deterministic:
   a clean copy beats a broken one, then the smaller URL wins; duplicate
   submodule copies are sorted the same way. `examples/schema --shuffle` is the
   check — three shuffled orders of the 629-file corpus produce byte-identical
   dumps, and `tests/049_schema_order_independent.rs` pins the rule.
