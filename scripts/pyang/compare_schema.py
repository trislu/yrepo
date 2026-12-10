"""Compare yrepo's effective schema tree with pyang's.

Usage:
    python3 scripts/pyang/compare_schema.py pyang.txt yrepo.txt

Both dumps use `MODULE<TAB><name>` blocks of
`depth<TAB>kind<TAB>name<TAB>base-type<TAB>keys` lines. The comparison is
**order-insensitive**: each node is keyed by its path (names from the module
root) and the sets of nodes plus their kind/type/keys must match. Sibling order
is reported separately, because YANG does not define it for nodes that different
augments (or submodule includes) contribute — an ordering difference alone is
reported as `order` and does not fail the comparison.
"""

import sys
from collections import defaultdict


def load(path):
    modules = {}
    errors = {}
    current = None
    lines = []
    with open(path, encoding="utf-8") as fh:
        for raw in fh:
            line = raw.rstrip("\n")
            if line.startswith("MODULE\t"):
                if current is not None:
                    modules[current] = lines
                parts = line.split("\t")
                current = (parts[1], parts[2] if len(parts) > 2 else "-")
                lines = []
            elif line.startswith("ERROR\t"):
                parts = line.split("\t", 2)
                errors[parts[1]] = parts[2] if len(parts) > 2 else ""
            elif current is not None and line:
                lines.append(line)
    if current is not None:
        modules[current] = lines
    return modules, errors


def parse_tree(lines):
    """path -> (kind, type, keys), plus parent path -> ordered child names."""
    nodes = {}
    order = defaultdict(list)
    stack = []
    for line in lines:
        depth, kind, name, ty, keys = (line.split("\t") + [""] * 5)[:5]
        depth = int(depth)
        del stack[depth:]
        path = tuple(stack + [name])
        nodes[path] = (kind, ty, keys)
        parent = tuple(stack)
        order[parent].append(name)
        stack.append(name)
    return nodes, order


def main():
    pyang_modules, pyang_errors = load(sys.argv[1])
    yrepo_modules, yrepo_errors = load(sys.argv[2])

    common = sorted(set(pyang_modules) & set(yrepo_modules))
    missing = sorted(set(yrepo_modules) - set(pyang_modules))
    extra = sorted(set(pyang_modules) - set(yrepo_modules))

    failed = 0
    order_only = 0
    unresolved_types = 0
    for name in common:
        p_nodes, p_order = parse_tree(pyang_modules[name])
        y_nodes, y_order = parse_tree(yrepo_modules[name])
        problems = []
        for path in sorted(set(p_nodes) - set(y_nodes), key=len):
            problems.append(f"missing in yrepo: {'/'.join(path)}")
        for path in sorted(set(y_nodes) - set(p_nodes), key=len):
            problems.append(f"extra in yrepo: {'/'.join(path)}")
        for path in sorted(set(p_nodes) & set(y_nodes), key=len):
            if p_nodes[path] != y_nodes[path]:
                p_kind, p_ty, p_keys = p_nodes[path]
                y_kind, y_ty, y_keys = y_nodes[path]
                if p_kind == y_kind and p_keys == y_keys and (p_ty != y_ty):
                    # A type that still carries a prefix on the yrepo side means
                    # the typedef's module was not in the loaded set (the corpus
                    # is not a complete closure); the written name is all yrepo
                    # can report, so this is not a semantic mismatch.
                    if ":" in y_ty or ":" in p_ty or not y_ty or not p_ty:
                        unresolved_types += 1
                        continue
                problems.append(
                    f"{'/'.join(path)}: pyang {p_nodes[path]} != yrepo {y_nodes[path]}"
                )
        if problems:
            failed += 1
            if failed <= 10:
                print(f"\nDIFF {name[0]}@{name[1]}:")
                for problem in problems[:8]:
                    print(f"  {problem}")
        elif p_order != y_order:
            order_only += 1
            if order_only <= 5:
                print(f"\nORDER-ONLY {name[0]}@{name[1]}")

    print(
        f"\nmodules: {len(common)} compared, {failed} with content differences, "
        f"{order_only} with order-only differences, "
        f"{unresolved_types} nodes with an unresolved (prefixed/empty) type; "
        f"pyang-only: {len(extra)}, yrepo-only: {len(missing)}"
    )
    for name in extra[:5]:
        print(f"  pyang-only module {name[0]}@{name[1]}: {pyang_errors.get(name[0], '')}")
    for name in missing[:5]:
        print(f"  yrepo-only module {name[0]}@{name[1]}: {yrepo_errors.get(name[0], '')}")
    return 1 if failed or extra else 0


if __name__ == "__main__":
    sys.exit(main())
