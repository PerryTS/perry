"""Read Rust functions as text when a parameter list destructures a struct.

`fn f(S { a }: S) { .. }` has a brace before its body. A gate that takes the
first brace after `fn` for the body reads the pattern and misses the function.
"""
import re

FN_NAME = re.compile(r"\bfn\s+(?:\$|r#)?\w+\s*")


def blank_param_braces(code: str) -> str:
    """`code`, comments already gone, with the braces inside the parameter
    lists of its functions replaced by spaces. Every offset stays the same."""
    out = None
    for fn in FN_NAME.finditer(code):
        i, end = fn.end(), len(code)
        if i < end and code[i] == "<":
            depth = 0
            while i < end and code[i] not in "{;":
                depth += (code[i] == "<") - (code[i] == ">" and code[i - 1] != "-")
                i += 1
                if depth == 0:
                    break
        if i >= end or code[i:i + 1].isspace():
            i = len(code) - len(code[i:].lstrip())
        if code[i:i + 1] != "(":
            continue
        depth = 0
        for i in range(i, end):
            c = code[i]
            if c in "([":
                depth += 1
            elif c in ")]":
                depth -= 1
                if depth == 0:
                    break
            elif c in "{}":
                out = out or list(code)
                out[i] = " "
            elif c == ";" and depth == 1:
                break
    return code if out is None else "".join(out)
