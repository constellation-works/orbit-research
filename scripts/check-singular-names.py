#!/usr/bin/env python3
"""STD-12 R1: a Rust module, source directory or source file is named in the singular.

A name ending in `s` fails unless ALLOWED holds it. Cargo fixes `tests`, `examples` and
`benches` as directories of a crate, and `src/**/tests` holds a module's unit tests. The
check reads names only, so a singular that ends in `s` belongs in ALLOWED. The other
layout rules of STD-12 are checked by the script docs/standards/check.sh runs.
"""

import re
import subprocess
import sys

ALLOWED = {"corpus"}
FIXED = {"tests", "examples", "benches"}
MODULE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]", re.MULTILINE)


def plural(name):
    return name.endswith("s") and name not in ALLOWED


def breaches(path, text):
    """The plural names in one source file: its path below the crate, and its modules."""
    folders = path.split("/")[2:-1]
    stem = path.rsplit("/", 1)[1].removesuffix(".rs")
    for name in folders + [stem] + MODULE.findall(text):
        if plural(name) and name not in FIXED:
            yield f"STD-12 §R1 {path}: `{name}`: name it in the singular"


def self_test():
    assert list(breaches("crates/a/src/panels.rs", "mod items;\n")) == [
        "STD-12 §R1 crates/a/src/panels.rs: `panels`: name it in the singular",
        "STD-12 §R1 crates/a/src/panels.rs: `items`: name it in the singular",
    ]
    assert list(breaches("crates/a/src/notes/mod.rs", ""))
    assert not list(breaches("crates/a/src/tests/corpus.rs", "pub(crate) mod tests {\n"))


def main():
    self_test()
    listing = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--",
         "crates/*.rs"],
        check=True, capture_output=True, text=True,
    ).stdout
    found = []
    paths = sorted(path for path in listing.split("\0") if path)
    for path in paths:
        try:
            with open(path, encoding="utf-8") as source:
                found += breaches(path, source.read())
        except FileNotFoundError:
            continue  # deleted in the working tree, not yet staged
    if not paths:
        sys.exit("singular names: no Rust source found under crates/")
    if found:
        sys.exit("\n".join(dict.fromkeys(found)))
    print(f"singular names: ok ({len(paths)} files)")


if __name__ == "__main__":
    main()
