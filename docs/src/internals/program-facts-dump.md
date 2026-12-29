# Program facts dump

`PERRY_FACTS_DUMP=<path>` writes what [program facts](program-facts.md) knows about a
program. This page explains the lines that start with `D `, for tools that read the
dump. The dump only observes: it never changes a fact, a cache key or the generated
code.

```sh
PERRY_FACTS_DUMP=facts.txt perry compile main.ts
grep '^D ' facts.txt
```

Each such line is `D ` and one JSON object. `record` names its kind and `unit` the
analysis that wrote it (`<whole>` for the whole program).

## Reading identities

- Node, token, function and layout numbers mean something only inside one `unit`.
- A source position is a module path and SWC's byte interval `[start, end)`, counted
  from 1. A zero position marks code that Perry generated or transformed. Do not attach
  it to a nearby expression.
- Across units, a function is identified by `declarationKey`, never by its name.
- The dump lists operations of the final HIR, not of the source. An expression that was
  erased or became a special native operation can be missing.

## Records of the analysis

| `record` | Content |
|---|---|
| `analysis` | Whether the solve was aborted, its work and its limit. An aborted dump proves nothing. |
| `site` | One property, element, call or `new` operation, with its nodes and possible callees. |
| `verdict` | The final decision for a site. |
| `copy-verdict` | The decision for each copy of the site; an inlined body is a copy. |
| `active` | A function the program can run. |
| `node` | The kinds of value a node can hold, its tokens, and where an unknown value came from. |
| `token` | A tracked object or function: category, layout, why it escaped, and the target and arguments of a bound function. |
| `function` | Declaration, parameters, `this`, result and enclosing function. |
| `layout` | A class or literal shape: declaration, parents and kind. |
| `top-field` | A field that can hold an unknown value. |

Value kinds are bits: number 1, string 2, boolean 4, null 8, undefined 16, bigint 32,
symbol 64, object 128, function 256.

## Records of unknown values

These explain why a value became unknown, or why an object escaped the analysis.

| `record` | Content |
|---|---|
| `unknown-call` | A call whose target is not known, and where that came from. |
| `call` | The source position of a call that another record names. |
| `escape-first`, `escape-cause` | How a token first escaped, and every cause. |
| `reach`, `entry-run` | Why a function counts as called from outside. |
| `copy-edges` | Where a node's value is copied to. |
| `top-predecessor` | The step before, on the first path by which an unknown value arrived. |
| `birth-*` | Why a key may be missing from an object when it is created. |
| `parameter-contract` | One for each function; always empty. |

## Limits

- An empty list of callees does not prove that the call never runs.
- Calls that Perry generates can have call number 0. That is not source call 0.
- The path of an unknown value is the first one found, not every one.
