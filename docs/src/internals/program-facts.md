# Program facts

What `perry-wpfacts` learns about a whole program, and how the code generator uses it. Read this
before you add a fact, or a lowering that depends on one.

The analysis follows values through the lowered program (HIR). It never uses a declared TypeScript
type. It runs once over all modules, and the body of a function counts only when the program can run
it. When a limit stops the analysis, its results prove nothing: the program is compiled without
facts, correct and slower, and one warning says so.

```sh
PERRY_FACTS_DUMP=facts.txt PERRY_FACTS_REPORT=1 perry compile main.ts
```

This writes [what the analysis knows](program-facts-dump.md) and prints its statistics.
`PERRY_PROGRAM_FACTS=0` compiles without facts, which tells you whether a fault comes from them.

## What a fact says

- who writes a field, and which keys an object surely has when it is created;
- which kinds of value a place can hold, and in which [representation](representation.md) it is
  stored;
- which objects escape to code that the analysis cannot see;
- which fields have a fixed position;
- which objects can be the receiver of an operation, and which functions a call can reach.

A known position does not prove that a property is there: a reserved field can hold a hole. A fact
about a typed array also needs proof that it cannot be detached or resized.

## How codegen uses facts

- A proven receiver and field gives one load or store at a fixed offset. Several possible layouts
  need a choice by class first.
- An unproven receiver keeps its guard and a complete generic path. There is no deoptimization.
- Code that runs through `eval` or `new Function` is modelled as code that can produce any value.
- A stored pointer still needs its write barrier, and a managed value still needs a
  [root](gc-rooting-invariant.md).
- A private getter is chosen by the class that declares it, not by the receiver's public layout. A
  constructor that returns another object can install private members on that object.

What a function learns from its own initializers is separate; see [Local binding type
evidence](local-binding-type-evidence.md).

## Dispatch obligations

`ProgramFacts::native_dispatch` lists named calls and member operations whose generic dispatch must
still be possible. A call leaves the list only with a **certificate**, which ties the target that
the analysis found to code that was emitted without a guard. Knowing the target is not enough.

- Every generated copy of a call must agree. If one copy is refused, the whole site stays open.
- The analysis, the driver and codegen use the same functions to decide which calls qualify, and the
  compiler asserts that they agree.
- Calls through an unknown receiver, an override, a changed prototype or a computed name stay open.
- `console.log` with an argument also needs proof that no thread starts and nothing listens on a
  diagnostics channel, because a listener runs before the text is formatted and can replace the
  arguments.

`crates/perry-wpfacts/src/derive/dispatch.rs` and `dispatch/builtin.rs` are the list of forms that
qualify. Nothing in the linker uses these records.

## Checking facts at run time {#checking}

| Set while compiling | What the program then does |
|---|---|
| `PERRY_VERIFY_FACTS=1` | Checks the claims that codegen used, and traps on entry to a function that the analysis called unreachable |
| `PERRY_CHECK_CONTRACTS=1` | Carries all claims, and the runtime checks each dynamic operation. Needs archives built with the `contract-checks` feature |

At the first false claim, `PERRY_VERIFY_FACTS` writes one line of JSON with `PERRY_FALSE_PROOF` to
stderr and ends the program with code 86. The line names the module, the byte offset, the claim and
what was found. Beside the program, `<output>.facts.jsonl` lists each claim and whether a check for
it was emitted. A claim without a check is not verified, and a run checks only the paths it takes.
`PERRY_CONTRACTS_REPORT=1`, set when you run the program, prints the number of checks that passed.

`PERRY_FACTS_ELIDE=0` keeps the analysis and leaves the checks in the code.
`PERRY_FACTS_CONSUMED=<path>` lists which places used a fact. [Generic fallback
diagnostics](fallback-diagnostics.md) says why a place did not.

## Where it is

The driver is `crates/perry/src/commands/compile/program_facts.rs`; its header lists the limits and
the other variables. The analysis is `crates/perry-wpfacts/src/`. Codegen reads `ProgramFactsView`
(`crates/perry-codegen/src/codegen/program_facts_view.rs`). The facts are part of the key of the
object cache.
