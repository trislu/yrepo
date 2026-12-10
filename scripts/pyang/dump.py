"""Dump pyang's statement tree in yrepo's `examples/statements.rs` format.

Usage:
    python3 scripts/pyang/dump.py <file.yang>...

Output, one block per file:

    BEGIN<TAB>path
    depth<TAB>keyword<TAB>arg
    ...
    END

`arg` is pyang's logical argument (quoted runs unquoted, folded, concatenated),
`-` when the statement has none. A file pyang rejects prints
`ERROR<TAB>path<TAB>line N: CODE arg` instead of a block. Pipe the output into
`compare.py` together with the `statements` example's dump.

Requires pyang (`pip install pyang`, or a virtualenv with it).
"""

import sys

from pyang import context, repository


def escape(text: str) -> str:
    out = []
    for ch in text:
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\r":
            out.append("\\r")
        elif ch == "\t":
            out.append("\\t")
        elif ord(ch) < 0x20:
            out.append("\\u%04x" % ord(ch))
        else:
            out.append(ch)
    return '"' + "".join(out) + '"'


def keyword(stmt) -> str:
    # Extension statements use a (prefix, name) tuple in pyang.
    if isinstance(stmt.keyword, tuple):
        return ":".join(stmt.keyword)
    return stmt.keyword


def dump(stmt, depth, out):
    arg = "-" if stmt.arg is None else escape(stmt.arg)
    out.append(f"{depth}\t{keyword(stmt)}\t{arg}")
    for sub in stmt.substmts:
        dump(sub, depth + 1, out)


def parse(path):
    repo = repository.FileRepository(no_path_recurse=True)
    ctx = context.Context(repo)
    with open(path, encoding="utf-8") as fh:
        text = fh.read()
    module = ctx.add_module(path, text)
    if module is None or ctx.errors:
        if not ctx.errors:
            return None, "no module"
        pos, code, arg = ctx.errors[0][:3]
        return None, f"line {pos.line}: {code} {arg}"
    return module, None


def main():
    for path in sys.argv[1:]:
        try:
            module, err = parse(path)
        except Exception as exc:  # noqa: BLE001 - a sweep must not stop on one file
            print(f"ERROR\t{path}\t{type(exc).__name__}: {exc}")
            continue
        if module is None:
            print(f"ERROR\t{path}\t{err}")
            continue
        lines = []
        dump(module, 0, lines)
        print(f"BEGIN\t{path}")
        for line in lines:
            print(line)
        print("END")


if __name__ == "__main__":
    main()
