#!/usr/bin/env python3
"""Fail a pull request whose added Rust lines under crates/ are mostly comments.

Counts the non-blank lines a diff adds to crates/*.rs: a line whose first
non-space characters are `//` (including `///` and `//!`) is a comment, any
other is code. The gate fails when comments exceed MAX_SHARE of the added
lines, once the diff adds at least MIN_LINES of them. A diff that adds no code
and removes more comment lines than it adds is a cleanup and passes. A comment
that only follows a moved or renamed file is the same comment: neither its
removed nor its added line counts.

  python3 scripts/check/check_comment_ratio.py --vs <base-sha>   # diff <base-sha>..HEAD
  python3 scripts/check/check_comment_ratio.py --self-test
"""
import argparse
import collections
import re
import subprocess
import sys

MAX_SHARE = 0.35
MIN_LINES = 20


FILE_NAME = re.compile(r"[\w./-]*[\w-](?:\.(?:py|sh|ps1|ts|mts|mjs|cjs|js|rs|md|json|txt|toml|yml)|/)(?!\w)")


def drop_moved_paths(lines):
    """Drop the comment pairs of one file that differ only in the file they name."""
    def key(line):
        text = line[1:].strip()
        named = FILE_NAME.sub("<file>", text)
        return named if text.startswith("//") and named != text else None

    gone = collections.Counter(key(l) for l in lines if l.startswith("-"))
    came = collections.Counter(key(l) for l in lines if l.startswith("+"))
    pairs = gone & came
    pairs.pop(None, None)
    left = {"-": pairs.copy(), "+": pairs.copy()}
    for line in lines:
        name = key(line)
        if name is not None and left.get(line[0], {}).get(name, 0) > 0:
            left[line[0]][name] -= 1
        else:
            yield line


def split_files(diff_text):
    """Yield (path, changed lines) per file; path is None for a deleted one."""
    path, lines = None, []
    for line in diff_text.splitlines():
        if line.startswith("+++ "):
            yield path, lines
            path, lines = (line[6:] if line.startswith("+++ b/") else None), []
        elif line.startswith(("+", "-")) and not line.startswith("--- "):
            lines.append(line)
    yield path, lines


def measure(diff_text):
    """Return (comment, code, per-file comment counts, removed comments) for a unified diff."""
    comment = code = removed = 0
    per_file = collections.Counter()
    for path, lines in split_files(diff_text):
        if path is None:
            continue
        for line in drop_moved_paths(lines):
            text = line[1:].strip()
            if line.startswith("-"):
                removed += text.startswith("//")
            elif text.startswith("//"):
                comment += 1
                per_file[path] += 1
            elif text:
                code += 1
    return comment, code, per_file, removed


def verdict(comment, code, removed=0):
    total = comment + code
    if code == 0 and comment < removed:
        return True
    return total < MIN_LINES or comment / total <= MAX_SHARE


def report(comment, code, per_file, removed):
    total = comment + code
    share = comment / total if total else 0.0
    print(f"check_comment_ratio: {comment} comment / {code} code lines added, {removed} comment lines removed "
          f"under crates/ ({share:.0%}, limit {MAX_SHARE:.0%} once {MIN_LINES}+ lines are added)")
    if verdict(comment, code, removed):
        return 0
    print("::error::Comments exceed the added-line limit. AGENTS.md \"Comments\": a comment earns its lines "
          "only by saying what the code cannot. Keep the invariant, delete the narration.")
    for path, n in per_file.most_common(10):
        print(f"  {n:5d}  {path}")
    return 1


def self_test():
    def diff(path, lines):
        return f"--- a/{path}\n+++ b/{path}\n@@ -0,0 +1 @@\n" + "".join(f"+{l}\n" for l in lines)

    heavy = diff("crates/x/src/a.rs", ["// why"] * 8 + ["let a = 1;"] * 12 + ["", "   "])
    assert measure(heavy)[:2] == (8, 12), measure(heavy)
    assert not verdict(*measure(heavy)[:2]), "40% comments must fail"
    light = diff("crates/x/src/a.rs", ["/// doc", "//! mod"] + ["x();"] * 18)
    assert measure(light)[:2] == (2, 18) and verdict(*measure(light)[:2])
    small = diff("crates/x/src/a.rs", ["// a"] * 10)
    assert verdict(*measure(small)[:2]), "diffs under MIN_LINES never fail"
    removed = "--- a/crates/x/src/a.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n" + "-// gone\n" * 30
    assert measure(removed)[:2] == (0, 0), "deleted lines are not added lines"
    def rewrite(added, gone, code=0):
        return (diff("crates/x/src/a.rs", ["// why"] * added + ["x();"] * code)
                + "-    /// gone\n" * gone)

    def passes(text):
        comment, code, _, gone = measure(text)
        return verdict(comment, code, gone)

    assert passes(rewrite(30, 31)), "a comment-only diff that shrinks comments passes"
    assert not passes(rewrite(30, 30)), "a comment-only diff that does not shrink them fails"
    assert not passes(rewrite(30, 90, code=1)), "a diff that adds code gets no credit for removals"
    assert measure(heavy)[2] == {"crates/x/src/a.rs": 8}
    def renamed(old, new):
        return f"--- a/crates/x/src/a.rs\n+++ b/crates/x/src/a.rs\n-{old}\n+{new}\n" * 30

    assert measure(renamed("/// See `scripts/a.py`.", "/// See `scripts/check/a.py`."))[0] == 0
    assert measure(renamed("/// See `scripts/a-b.py`.", "/// See `scripts/check/b.py`."))[0] == 0
    assert measure(renamed("/// See `scripts/a.py`.", "/// Read `scripts/check/a.py`."))[0] == 30
    assert measure(renamed("/// Reads `self.foo`.", "/// Reads `self.bar`."))[0] == 30
    assert measure(renamed("/// either one", "/// one or the other"))[0] == 30
    print("check_comment_ratio: self-test ok")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--vs", metavar="BASE", help="diff BASE..HEAD")
    group.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    # Pin the header shape measure() parses, whatever the user's or runner's git config says.
    diff_text = subprocess.run(
        ["git", "-c", "core.quotePath=false", "diff", "--no-ext-diff", "--src-prefix=a/", "--dst-prefix=b/",
         "--unified=0", "--no-renames", "--no-color", args.vs, "HEAD", "--", "crates/*.rs"],
        check=True, capture_output=True, text=True, errors="replace",
    ).stdout
    return report(*measure(diff_text))


if __name__ == "__main__":
    sys.exit(main())
