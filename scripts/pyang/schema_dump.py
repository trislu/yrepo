"""Dump pyang's effective schema tree in `examples/schema.rs` format.

Usage:
    python3 scripts/pyang/schema_dump.py --dir <dir> [--dir <dir>…]
    python3 scripts/pyang/schema_dump.py <root.yang> [--path <dir>…]

The first form loads every `*.yang` under the directories into one context,
validates once and dumps every module — the same set the yrepo side compiles.
The second form loads a single root module plus the search paths. Prints the
expanded tree:

    MODULE<TAB><name><TAB><revision|->
    depth<TAB>kind<TAB>name<TAB>base-type<TAB>keys

`base-type` is pyang's resolved type name (`i_type.name`: the RFC 7950 builtin
the typedef chain ends at), `keys` the list's key leaf names. A module pyang
cannot validate prints `ERROR<TAB><name><TAB><reason>` instead.

Compare with `compare_schema.py` against `cargo run --example schema`.
"""

import sys

from pyang import context, repository


def find_root(paths, name):
    for path in paths:
        for candidate in (f"{path}/{name}.yang", f"{path}/{name}"):
            try:
                with open(candidate, encoding="utf-8") as fh:
                    return candidate, fh.read()
            except OSError:
                continue
    return None, None


def load(root_file, paths):
    import os

    repo = repository.FileRepository(os.pathsep.join(paths), no_path_recurse=False)
    ctx = context.Context(repo)
    with open(root_file, encoding="utf-8") as fh:
        text = fh.read()
    module = ctx.add_module(root_file, text)
    if module is None:
        return None, "unparsable"
    ctx.validate()
    if ctx.errors:
        pos, code, arg = ctx.errors[0][:3]
        return None, f"line {pos.line}: {code} {arg}"
    return module, None


def walk(root, out):
    import os

    for entry in sorted(os.listdir(root)):
        path = os.path.join(root, entry)
        if os.path.isdir(path):
            walk(path, out)
        elif path.endswith(".yang"):
            out.append(path)


def revision_of(module):
    latest = getattr(module, "i_latest_revision", None)
    return latest or "-" 


def build(node):
    """Normalize one pyang node into (kind, name, type, keys, children).

    pyang represents an `augment` into an `input`/`output` as a synthetic
    `__tmp_augment__` sibling that repeats the target's name; merge its children
    into that target so the tree shows the augmented node directly, like yrepo.
    """
    kind = node.keyword
    type_name = ""
    if kind in ("leaf", "leaf-list"):
        ty = node.search_one("type")
        spec = getattr(ty, "i_type_spec", None) if ty is not None else None
        type_name = getattr(spec, "name", "") or ""
    keys = ",".join(k.arg for k in (getattr(node, "i_key", None) or []))
    children = []
    for child in getattr(node, "i_children", None) or []:
        if child.keyword == "__tmp_augment__":
            target = None
            for candidate in children:
                if candidate[1] == child.arg and candidate[0] in ("input", "output"):
                    target = candidate
                    break
            if target is None and children:
                target = children[-1]
            if target is not None:
                target[4].extend(
                    build(grand) for grand in (getattr(child, "i_children", None) or [])
                )
            continue
        children.append(build(child))
    return [kind, node.arg, type_name, keys, children]


def dump(node, depth, out):
    kind, name, type_name, keys, children = node
    out.append(f"{depth}\t{kind}\t{name}\t{type_name}\t{keys}")
    for child in children:
        dump(child, depth + 1, out)


def dump_module(module):
    lines = []
    for child in module.i_children:
        dump(build(child), 0, lines)
    print(f"MODULE\t{module.arg}\t{revision_of(module)}")
    for line in lines:
        print(line)


def main():
    args = sys.argv[1:]
    paths = []
    roots = []
    dirs = []
    i = 0
    while i < len(args):
        if args[i] == "--path":
            i += 1
            paths.append(args[i])
        elif args[i] == "--dir":
            i += 1
            dirs.append(args[i])
        else:
            roots.append(args[i])
        i += 1

    if dirs:
        import os

        files = []
        for directory in dirs:
            walk(directory, files)
            paths.append(directory)
        repo = repository.FileRepository(
            os.pathsep.join(paths), no_path_recurse=False
        )
        ctx = context.Context(repo)
        for path in files:
            try:
                with open(path, encoding="utf-8") as fh:
                    text = fh.read()
            except OSError:
                continue
            ctx.add_module(path, text)
        ctx.validate()
        errors_by_module = {}
        for pos, code, arg in ctx.errors:
            top = getattr(pos, "top", None)
            key = top.arg if top is not None else "-"
            errors_by_module.setdefault(key, []).append(f"line {pos.line}: {code} {arg}")
        for (_name, _rev), module in sorted(ctx.modules.items()):
            if module.keyword != "module":
                continue  # submodules are folded into the parent
            if module.arg in errors_by_module:
                print(f"ERROR\t{module.arg}\t{errors_by_module[module.arg][0]}")
                continue
            dump_module(module)
        return 0

    if not roots:
        print("usage: schema_dump.py (--dir <dir>… | <root.yang>) [--path <dir>…]", file=sys.stderr)
        return 2
    status = 0
    for root in roots:
        module, err = load(root, paths)
        if module is None:
            print(f"ERROR\t{root}\t{err}")
            status = 1
            continue
        dump_module(module)
    return status


if __name__ == "__main__":
    sys.exit(main())
