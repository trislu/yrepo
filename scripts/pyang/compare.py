"""Compare a pyang dump with a yrepo dump (`scripts/pyang/dump.py`).

Usage:
    python3 scripts/pyang/compare.py pyang.txt yrepo.txt

Both files use the `BEGIN path` / `depth<TAB>keyword<TAB>arg` / `END` format.
Reports the number of files both sides parsed, how many trees differ (with the
first differing line of the first ten), and the files only one side accepted.
"""

import sys


def load(path):
    trees = {}
    errors = {}
    current = None
    lines = []
    with open(path, encoding="utf-8") as fh:
        for raw in fh:
            line = raw.rstrip("\n")
            if line.startswith("BEGIN\t"):
                current = line.split("\t", 1)[1]
                lines = []
            elif line == "END":
                if current is not None:
                    trees[current] = lines
                current = None
            elif line.startswith("ERROR\t"):
                parts = line.split("\t", 2)
                errors[parts[1]] = parts[2] if len(parts) > 2 else ""
            elif current is not None:
                lines.append(line)
    return trees, errors


def main():
    pyang_trees, pyang_errors = load(sys.argv[1])
    yrepo_trees, yrepo_errors = load(sys.argv[2])

    all_files = sorted(set(pyang_trees) | set(pyang_errors) | set(yrepo_trees) | set(yrepo_errors))
    both = differing = only_pyang = only_yrepo = 0
    print(f"files: {len(all_files)}")
    for f in all_files:
        p_ok = f in pyang_trees
        y_ok = f in yrepo_trees
        if p_ok and y_ok:
            both += 1
            if pyang_trees[f] != yrepo_trees[f]:
                differing += 1
                if differing <= 10:
                    p, y = pyang_trees[f], yrepo_trees[f]
                    for i in range(max(len(p), len(y))):
                        a = p[i] if i < len(p) else "<missing>"
                        b = y[i] if i < len(y) else "<missing>"
                        if a != b:
                            print(f"\nDIFF {f} line {i}:\n  pyang: {a}\n  yrepo: {b}")
                            break
        elif p_ok and not y_ok:
            only_pyang += 1
            if only_pyang <= 10:
                print(f"\nONLY PYANG {f}: yrepo: {yrepo_errors.get(f, 'no root')}")
        elif y_ok and not p_ok:
            only_yrepo += 1
            if only_yrepo <= 10:
                print(f"\nONLY YREPO {f}: pyang: {pyang_errors.get(f, 'error')}")
    print(
        f"\nboth parsed: {both}, trees differ: {differing}, "
        f"pyang-only: {only_pyang}, yrepo-only: {only_yrepo}"
    )


if __name__ == "__main__":
    main()
