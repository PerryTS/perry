# Environment variables for work on Perry

These variables serve people who change Perry: they trace, check and limit it, or turn
one part of it off to find a fault. Nothing here is a promise to users, who have
[their own page](../cli/environment.md).

There are two kinds, and each part of Perry has a section for both:

- **Tools** print, check, slow down or limit something.
- **Switches** each belong to one optimization or fix. It is on, and `0` turns it off, to
  compare the two or to find out which one causes a fault. The sentence says what
  happens while it is on.

In the column of values, `1` alone means that the variable is off and `1` turns it on.
`0` alone means that it is on and `0` turns it off. The default stands in parentheses.

`scripts/env_variables.py` prints where each variable is read and which script, test or
page names it. `scripts/env_variables.py --check` runs with the lint checks: every
variable that the code reads has one row here or on the page for users, and no page
names a variable that is gone. A new variable that changes the output of the compiler
also belongs in `crates/perry/src/commands/compile/compile_env.rs`.

Variables that begin with `PERRY_TEST_`, and those that only test code reads, have no
row: the test that reads one says what it does.

## Compiler: tools

| Variable | Values | What it does |
|---|---|---|
| `PERRY_COLLECT_ONLY` | `1` | Stops after the modules are collected and writes the list to `audit.json` in the cache directory. |
| `PERRY_DEBUG_CJS_WRAP` | `1` | Prints the text that wraps each CommonJS module. |
| `PERRY_INLINE_DEBUG` | `1` | Prints which modules and functions the cross-module inliner sees. |
| `PERRY_EVAL_DIAG` | `1` | Prints how each `eval` and `new Function` call is classified. |
| `PERRY_FETCH_DIAG` | `1` | Prints which module makes the program need `fetch`. |
| `PERRY_SYNC_PROGRAM_DIAG` | `1` | Prints whether the program needs an event loop, and why. |
| `PERRY_TREE_SHAKE_DIAG` | `1` | Prints how many modules tree shaking removed. |
| `PERRY_EXPORT_DEMAND_REPORT` | file | Writes, per module, the declarations that no used export needs. |
| `PERRY_DYNAMIC_REACH_REPORT` | file | Writes which dynamic `import()` targets can run. |
| `PERRY_DYNAMIC_REACH_MAX_WORK` | work units (the budget of the analysis) | Stops the pass that finds those targets earlier. |
| `PERRY_REACH_REPORT` | `1` | Reports which runtime functions the program can reach; no cache is used. |
| `PERRY_REALM_REACH` | `1` | Prints how much of the built-in objects the program can reach, and why. |
| `PERRY_REALM_REACH_NAMES` | file | Takes the reached built-in names from a file; the gate of that analysis uses it. |
| `PERRY_REALM_TEST_FIXTURE` | `1` | Emits a test table of built-in objects into the program. |
| `PERRY_SOURCE_NEED_REPORT` | `1` | Reports which function source texts the binary has to keep. |
| `PERRY_RETAIN_ALL_SOURCE` | `1` | Keeps every function source text, also those the compiler would drop. |
| `PERRY_PROTO_CENSUS_REPORT` | `1` | Prints the count of places where native code meets a prototype. |
| `PERRY_STATIC_SHAPE_IDS_REPORT` | `1` | Prints how many object shapes got a number at compile time. |
| `PERRY_STATIC_WRITE_REPORT` | `1` | Prints each call that goes through a built-in the program has replaced. |
| `PERRY_NODE_NS_REPORT` | `1` | Prints each call of a Node module function, and the write that keeps it from being a direct call. |
| `PERRY_ENUM_IMAGE_CENSUS` | `1` | Prints which TypeScript enums could not become constant data. |
| `PERRY_NATIVEINST_DIAG` | `1` | Prints each variable that is marked as an instance of a native class. |
| `PERRY_CLASS_CAPTURE_DIAG` | `1` | Prints where each class keeps the outer variables it uses. |
| `PERRY_TRACE_RELOWER` | `1` | Counts source nodes that are lowered more than once. |
| `PERRY_5951_TRACE` | `1` | Prints the outer variables that classes share and that become cells. |
| `PERRY_5951_NO_RETYPE` | `1` | Leaves the declared type on such variables, to find a fault in that step. |
| `PERRY_5951_SKIP_MODS` | parts of module names, separated by commas | Skips that step for these modules, to find a fault in it. |
| `PERRY_NO_5951` | `1` | Skips that step for every module. |
| `PERRY_NO_CLASS_ENV` | `1` | Copies the outer variables into every instance of a class, to find a fault in the shared form. |
| `PERRY_DEFOREST_DEBUG` | `1` | Prints the functions whose temporary arrays the compiler removes. |
| `PERRY_GUARD_BIND_TRACE` | `1` | Prints each function in which a tested property is read once and kept. |
| `PERRY_FNINFER_DUMP` | file | Writes the parameter types that Perry infers from the calls. |
| `PERRY_FNINFER_ONLY` | `1` | Exits after that file is written. |
| `PERRY_FNINFER_STRICT` | `1` | Infers for that file with the strict rules. |
| `PERRY_FNINFER_APPLY` | `scalars`, `classes` (off) | Uses the inferred types in the compile. |
| `PERRY_FNINFER_REPORT` | `1` | Prints how many parameters got a type that way. |
| `PERRY_FNINFER_TRACE` | function name | Prints the sources of the types of this function. |
| `PERRY_FNINFER_SABOTAGE` | `1` | Applies wrong types, to prove that the checks at run time find them. |
| `PERRY_DEV_RECORD_CHECK` | `1` or a file | Checks the notes of what each module read, on which `perry dev` decides what to reuse. |
| `PERRY_CACHE_DEBUG_KEY` | `1` | Prints why a cache had an entry or not. |
| `PERRY_CACHE_DEBUG_HIR` | `1` | Writes the compiler's form of each module that the cache did not have. |
| `PERRY_CHECK_KEY_SLICE` | `1` | Compiles modules that the cache has and compares the results. |
| `PERRY_CHECK_UNIT_CACHE` | `1` | Compiles LLVM units and analyses programs that the store has, and compares the results. |
| `PERRY_INCR_VERIFY` | `1` | Computes reused results again and stops the build on a difference. |
| `PERRY_DISABLE_BUILD_CACHE` | `1` | Does not reuse a finished build, but keeps the other caches. |
| `PERRY_NO_LINK_CACHE` | `1` | Links again although nothing changed. |
| `PERRY_NO_ARCHIVE_CACHE` | `1` | Prepares the library archives again. |
| `PERRY_OBJECT_CACHE_BUILD_ID` | text | Replaces the identity of the compiler in the cache keys. |
| `PERRY_FALLBACK_DIAG` | `1` | Marks each place that calls the general runtime path, so that a profile can name it. |
| `PERRY_CLASS_ID_BAND` | number | Sets how many class numbers each module gets. |
| `PERRY_NODE_TARGET` | version (`unknown`) | The Node version written into a compatibility report. |
| `PERRY_WASM_DEBUG_IMPORTS` | `1` | Prints how the imports between modules of a web build resolve. |
| `PERRY_PRECOMPILE_CAPTURE` | set by Perry | Marks the child process that runs the `precompile()` calls of a program. |
| `PERRY_FORCE_WELL_KNOWN` | module names | Links the native versions of these packages although the program does not import them. |
| `PERRY_DISABLE_WELL_KNOWN` | `1` | Uses no native version of an npm package. |
| `PERRY_NO_AUTO_OPTIMIZE` | `1` | Compiles a tiny program in the ordinary way; it does not do all that `--no-auto-optimize` does. |

## Compiler: switches

| Variable | Values | What it does |
|---|---|---|
| `PERRY_EXPORT_DEMAND` | `0` | Leaves out declarations that no used export needs. |
| `PERRY_DYNAMIC_REACH` | `0` | Leaves out dynamic `import()` targets that no running code can reach. |
| `PERRY_NO_REEXPORT_PRUNE` | `1` turns it off (on) | Skips modules that a re-export names but nobody uses. |
| `PERRY_CONSTFN_SHAPE` | `0` | Gives constant function objects a shape at compile time. |
| `PERRY_LITERAL_FOR_OF` | `0` | Turns a `for...of` over an array literal into plain code. |
| `PERRY_FOR_OF_PATTERN_PROTOCOL` | `0` | Follows the iterator protocol for a pattern in the head of a `for...of`; off is wrong for iterators. |
| `PERRY_LOOP_PROPERTY_HOIST` | `0` | Reads an array property once before a loop. |
| `PERRY_COUNTED_WHILE` | `0` | Treats a `while` loop with a counter like a `for` loop. |
| `PERRY_COERCED_STORE` | `0` | Uses the converted value of a store such as `x = x \| 0` directly. |
| `PERRY_CONST_ARITH` | `0` | Computes constant numbers of a module at compile time. |
| `PERRY_GUARD_BIND` | `0` | Reads a property once when a test and its use both read it. |
| `PERRY_INLINE_LOOP_HELPER` | `0` turns it off, `diag` reports (on) | Puts a small function that is one loop into its caller. |
| `PERRY_INLINE_PURE_ARGS` | `0` | Inlines a call when its arguments can be read in any order. |
| `PERRY_PROP_CSE` | `0` | Reads the same property once instead of twice. |
| `PERRY_ARRAY_METHOD_TIERS` | `0` | Uses direct code for array methods on a proven array. |
| `PERRY_PUSH_METHOD_TIERS` | `0` | Uses direct code for `push` on a proven array. |

## Whole-program analysis: tools

| Variable | Values | What it does |
|---|---|---|
| `PERRY_FACTS_REPORT` | `1` | Prints how much work the analysis did and what it proved. |
| `PERRY_FACTS_PROFILE` | `1` | Prints the time of each phase of the analysis. |
| `PERRY_FACTS_EXPLAIN` | `1` | Records why a fact could not be proven. |
| `PERRY_FACTS_DUMP` | file | Writes the facts, and lets some code generation rules report their choices. |
| `PERRY_FACTS_ONLY` | `1` | Exits after that file is written. |
| `PERRY_FACTS_SUPPRESS_BIRTH` | birth site | Leaves one object out of the analysis; only with `PERRY_FACTS_ONLY=1`. |
| `PERRY_FACTS_RELATIONS` | `1` | Adds the relations between values to the file, for an independent check. |
| `PERRY_FACTS_PROVENANCE` | `1` | Writes where each value came from into a second file. |
| `PERRY_FACTS_BUDGET_SECS` | seconds (no limit) | Stops the analysis after this time. |
| `PERRY_FACTS_MAX_PTS` | number (no limit) | Stops the analysis when its sets of objects reach this size. |
| `PERRY_FACTS_CURVE_STEP` | work units | Sets how often the growth of the analysis is printed. |
| `PERRY_FACTS_ORDER` | `fifo`, `lifo`, `shuffle:<seed>` (`fifo`) | Sets the order of the work, which must not change the result. |
| `PERRY_FACTS_ACTIVATION_CHECK` | `1` | Runs the reachability pass a second time and compares. |
| `PERRY_FACTS_ABORT_TOP` | `1` | Treats a stopped analysis as one that knows nothing, in the file it writes. |
| `PERRY_FACTS_BIRTH_CENSUS` | `1` | Counts the places where objects are created. |
| `PERRY_FACTS_SABOTAGE` | rule name | Breaks one rule on purpose, to prove that a test finds the fault. |
| `PERRY_FACTS_WEBS_SABOTAGE` | kind of transfer | Breaks one part of the variable-version rule on purpose. |
| `PERRY_FACTS_WHY` | `1` | Records how each value got where it is. |
| `PERRY_FACTS_WHY_AT` | nodes, separated by commas | Prints the chain of reasons for these nodes. |
| `PERRY_FACTS_WHY_ARRIVE` | `1` | Adds how each value arrived to that chain. |
| `PERRY_FACTS_WHY_CHAIN_TOK` | object number | Prints the chain of one object only. |
| `PERRY_FACTS_WHY_ACT` | part of a function name | Prints which call first makes a function run. |
| `PERRY_FACTS_WHY_LOOKUP` | property name | Prints the inputs of each lookup of this property. |
| `PERRY_FACTS_WHY_INDEXED` | `1` | Prints why the length of a typed array is not known. |
| `PERRY_FACTS_WHY_SYMREAD` | `1` | Prints reads under a symbol key. |
| `PERRY_FACTS_ARR_WHY` | `1` | Prints which element keeps an array in the general form. |
| `PERRY_FACTS_ZERO_SIGN_WHY` | node | Prints why a number may be `-0`. |
| `PERRY_FACTS_ZERO_ABSORB_WHY` | `1` | Prints the places where the sign of a zero does not matter. |
| `PERRY_FACTS_STOP` | `hold`, `realm`, `realm-all` | Stops at the first object that is given up and explains it. |
| `PERRY_FACTS_STOP_SOLVE` | number | Applies that stop in the n-th run of the solver only. |
| `PERRY_FACTS_STOP_ON_TOP` | `1` | Stops at the first unknown value and explains it. |
| `PERRY_FACTS_STOP_ON_TOP_SKIP` | number (0) | Skips this many unknown values first. |
| `PERRY_FACTS_STOP_ON_TOP_CLASS` | letters from `S`, `A`, `M` | Stops only at these kinds of unknown value. |
| `PERRY_FACTS_STOP_ON_ANYKEY` | `1` | Stops at the first property name that is not known. |
| `PERRY_FACTS_STOP_ON_ANYKEY_SKIP` | number (0) | Skips this many such names first. |
| `PERRY_FACTS_ANYKEY_TRACE` | `1` | Prints each write that may hit any property of a built-in object. |
| `PERRY_FACTS_ENUMDEL_DIAG` | `1` | Prints when a deletion ends what is known about the order of keys. |
| `PERRY_FACTS_FORIN_PATH_COUNT` | `1` | Prints each `for...in` over a property and what guards it. |
| `PERRY_FACTS_LEDGER` | file | Writes every object that is given up and what caused it, and then stops. |
| `PERRY_FACTS_LEDGER_DROP` | causes, separated by commas | Solves again without these causes, to see what they cost. |
| `PERRY_BLAST` | `1` | Writes the graph behind that list. |
| `PERRY_FACTS_WEBS_REPORT` | `1` | Prints the totals of the variable-version rule. |
| `PERRY_FACTS_WEBS_MISS` | `1` | Prints each place that rule did not cover. |
| `PERRY_FACTS_CONSUMED` | file | Records which facts the code generator used. |
| `PERRY_FACTS_ELIDE_TRACE` | `1` | Prints each check that a fact removed. |
| `PERRY_FACTS_INT_CELLS_CENSUS` | `1` | Prints the shared variables that are kept as integers. |
| `PERRY_FACTS_DCE` | `1` | Replaces functions that never run with a trap; a fault in the analysis then stops the program. |
| `PERRY_FACTS_VALUE_RECORDS` | `1` | Passes small objects as plain values; not finished. |
| `PERRY_FACTS_OPTIMISTIC_JSON_KEY` | `1` | Assumes that keys of parsed JSON never collide with built-in names; for measurement only, it can be wrong. |
| `PERRY_CLIFFC_DIAG` | `1` | Prints which native code writes a property. |
| `PERRY_HIRPOS_SAMPLE` | kind of expression | Prints expressions of this kind that have no source position. |
| `PERRY_K3_CENSUS` | file | Writes a count of the objects by how exactly they are known. |
| `PERRY_PN151_DIAG` | `1` | Prints which built-in member reads end in an unknown value. |
| `PERRY_TA_SLICE_DIAG` | `1` | Prints what is known about each typed-array `slice`. |
| `PERRY_TOPSTOP_TOPFROM` | `1` | Adds where the unknown value came from to the report of a stop. |
| `PERRY_TOPSTOP_VIAHOLD` | `1` | Prints every step in the report of a stop. |
| `PERRY_VALUE_RECORDS_TRACE` | `1` | Prints which objects are passed as plain values. |
| `PERRY_WPF_ANYFALL` | `1` | Prints each built-in function that the analysis does not know. |
| `PERRY_WPF_ENUMDIAG` | `1` | Prints each decision about the order of keys. |
| `PERRY_WPF_FILTER_CHECK` | `1` | Checks the rule for truthy fields. |
| `PERRY_WPF_FORINDIAG` | `1` | Prints why a `for...in` body runs with every key. |
| `PERRY_WPF_IMPLSRC` | `1` | Prints which operation calls a conversion method of an object. |
| `PERRY_WPF_KEYREAD` | `1` | Prints the names that a fixed list of three.js functions reads. |
| `PERRY_WPF_NO_THIS_HOST` | `1` | Does not narrow the fields of `this` after a test. |
| `PERRY_WPF_RESTFRONTDIAG` | `1` | Prints where the start of a rest array becomes unknown. |
| `PERRY_WPF_STOP_AFTER_ESCAPES` | number | Stops after the n-th object that unknown code can reach. |
| `PERRY_WPF_THIS_HOST` | `all` (tests on one field only) | Narrows the fields of `this` after every kind of test. |
| `PERRY_WPF_UNKSRC` | `1` | Lists the statements that count as unknown code. |

## Whole-program analysis: switches

| Variable | Values | What it does |
|---|---|---|
| `PERRY_FACTS_ABUF_LEN` | `0` | Knows the length of a buffer whose constructor is called through a variable. |
| `PERRY_FACTS_ARGALIAS` | `0` | Knows that `arguments` and the parameters share their values. |
| `PERRY_FACTS_ARGSBIRTH` | `0` | Keeps the `arguments` objects of different calls apart. |
| `PERRY_FACTS_ARGSFN` | `0` | Keeps the rest arrays of different functions apart. |
| `PERRY_FACTS_ARGSKEY` | `0` | Keeps calls apart by a constant read such as `arguments[0]`. |
| `PERRY_FACTS_ARGSRUN` | `0` | Gives each call its own rest array; off is wrong. |
| `PERRY_FACTS_ARRAY_FIELDS` | `0` | Knows the element type of an array in a field. |
| `PERRY_FACTS_ARRAY_FLOOR` | `0` | Knows the smallest length of an array that grows. |
| `PERRY_FACTS_ARRAY_LENGTHS` | `0` | Knows the range of array lengths. |
| `PERRY_FACTS_ARRAY_METHOD_SITES` | `0` | Proves that an array method call reaches the built-in method. |
| `PERRY_FACTS_ARRAY_REPS` | `0` | Knows arrays whose elements all have one type. |
| `PERRY_ARRAY_FILL_BIRTH` | `0` | Knows an array that is created and then filled in one loop. |
| `PERRY_FACTS_ASYNCRES` | `0` | Knows what `AsyncResource` of `node:async_hooks` does. |
| `PERRY_FACTS_AT_REST` | `0` | Knows which array elements and fields can be stored as 32-bit integers. |
| `PERRY_FACTS_ATOMICS_NS` | `0` | Knows the functions of `Atomics`. |
| `PERRY_FACTS_BOOLEANS` | `0` | Knows values that are always a Boolean. |
| `PERRY_FACTS_BYTES_OPERAND` | `0` | Knows that writing a file only reads the bytes given. |
| `PERRY_FACTS_CALL_KEY_ENTRIES` | `0` | Knows which methods a call under a computed name can reach. |
| `PERRY_FACTS_CALL_KINDS` | `0` | Knows the type of the result of a call. |
| `PERRY_FACTS_CANONICAL_NUMBERS` | `0` | Knows element reads that always give a plain number. |
| `PERRY_FACTS_CASE_TYPEOF` | `0` | Uses `switch (typeof x)` to narrow the type of `x`. |
| `PERRY_FACTS_CELL_GUARD` | `0` | Narrows a variable that a closure shares, until other code can run. |
| `PERRY_FACTS_CJSEND` | `0` | Creates the record of a CommonJS module with the value that the module assigns to `module.exports`. |
| `PERRY_FACTS_COLLECTION_SITES` | `0` | Proves that a value is a `Map` or a `Set`. |
| `PERRY_FACTS_COMPARE_DEMAND` | `0` | Prefers an integer for a value compared with an integer constant. |
| `PERRY_FACTS_CONST_ARRAYS` | `0` | Knows arrays that never change, and their contents. |
| `PERRY_FACTS_CONST_NUMBERS` | `0` | Knows variables that hold one constant number. |
| `PERRY_FACTS_CONSTSRC` | `0` | Shares constant operands in the analysis, which saves memory. |
| `PERRY_FACTS_CREATE_EXACT` | `0` | Knows that `Object.create(null)` has no `Object.prototype`. |
| `PERRY_FACTS_CREATEPROPS` | `0` | Knows the properties that `Object.create(o, props)` defines. |
| `PERRY_FACTS_CTOR_ORDER` | `0` | Sees a constructor that adds properties out of order; off is wrong. |
| `PERRY_FACTS_DEADARM` | `0` | Ignores values from a branch that never runs. |
| `PERRY_FACTS_DECLARED_GETTER_RESULTS` | `0` | Knows the results of built-in getters. |
| `PERRY_FACTS_DELSYM` | `0` | Knows that deleting a symbol key leaves the text keys alone. |
| `PERRY_FACTS_DIFF_CLIP` | `0` | Uses a test of a difference, such as `n - pos < 4`, to limit both numbers. |
| `PERRY_FACTS_DV_READONLY` | `0` | Knows a `DataView` that is only read. |
| `PERRY_FACTS_DYNSRC` | `0` | Knows that the text given to `new Function` is only read as text. |
| `PERRY_FACTS_E6NOSEED` | `0` | Keeps the fields known after `Object.setPrototypeOf`. |
| `PERRY_FACTS_EEBORN` | `0` | Knows the methods of an event emitter that the runtime creates. |
| `PERRY_FACTS_EECELL` | `0` | Treats the listener table that a subclass of `EventEmitter` is born with as the runtime's own. |
| `PERRY_FACTS_EEDECLARED` | `0` | Counts the effect of adding a listener once. |
| `PERRY_FACTS_EEINIT` | `0` | Knows the internal fields of a new event emitter. |
| `PERRY_FACTS_EEREALM` | `0` | Treats the listener table of a native emitter as the runtime's own. |
| `PERRY_FACTS_EESTORE` | `0` | Sees program code that writes into a listener table. |
| `PERRY_FACTS_ELEM_UNDEF` | `0` | Knows when an element read cannot be past the end. |
| `PERRY_FACTS_ELIDE` | `0` | Lets the code generator drop checks that a fact makes needless. |
| `PERRY_FACTS_EMPTY_PFX` | `0` | Knows text that starts with an empty string. |
| `PERRY_FACTS_END_RELAY` | `0` | Keeps a number range exact at the end of a branch. |
| `PERRY_FACTS_ENUM_ERROR` | `0` | Knows that the built-in properties of an error are not enumerable. |
| `PERRY_FACTS_ENUMHEAD` | `0` | Knows that the object of a `for...in` does not change in the loop. |
| `PERRY_FACTS_ERROR_OWN` | `0` | Knows the own enumerable properties of an error. |
| `PERRY_FACTS_ERRSTR_PRIM` | `0` | Knows that `Error.prototype.toString` rejects a primitive `this`. |
| `PERRY_FACTS_EXACT_RULES` | `0` | Keeps the result of a range rule exact. |
| `PERRY_FACTS_FAMILY_LINK` | `0` off, `full` (partial) | Leaves those parts of the runtime out of the link. |
| `PERRY_FACTS_FAMILY_REACH` | `0` | Finds the parts of the runtime that the program cannot need. |
| `PERRY_FACTS_FIELD_READ_CALLS` | `0` | Knows small functions that only read a field. |
| `PERRY_FACTS_FILTER_DEMAND` | `0` | Carries the wish for an integer through tests. |
| `PERRY_FACTS_FNBIRTH` | `0` | Keeps the closures of different calls apart. |
| `PERRY_FACTS_FNPROTO` | `0` | Knows names that `Function.prototype` does not have. |
| `PERRY_FACTS_FOR_ASSIGN` | `0` | Narrows a counter that the `for` head assigns. |
| `PERRY_FACTS_FORIN_HEADKEY` | `0` | Knows the key of a `for...in` whose head assigns a variable. |
| `PERRY_FACTS_FORIN_NARROW` | `0` | Keeps what is known about the type of an outer variable inside a `for...in`. |
| `PERRY_FACTS_FORIN_SAMEKEY` | `0` | Knows that `d[k] = s[k]` in a `for...in` copies the same key. |
| `PERRY_FACTS_FORIN_SAMEKEY_ENUM` | `0` | Knows that such a read sees enumerable properties only. |
| `PERRY_FACTS_FROMARGS` | `0` | Knows what `Array.from(arguments)` holds. |
| `PERRY_FACTS_GATE_CALLEE` | `0` | Keeps calls apart when the function comes from a branch that may not run. |
| `PERRY_FACTS_GENERATOR_SOURCES` | `0` | Knows a `for...of` over a generator, so that the loop can resume it directly. |
| `PERRY_FACTS_GIVENOP` | `0` | Knows objects whose prototype chain has nothing enumerable. |
| `PERRY_FACTS_GUARD_BACKEDGE` | `0` | Uses a test that leaves a loop in the next round. |
| `PERRY_FACTS_GUARD_PRESENCE` | `0` | Uses a test for `null` and `undefined`. |
| `PERRY_FACTS_GUARD_RANGES` | `0` | Uses a comparison to limit a number. |
| `PERRY_FACTS_GUARD_REGIONS` | `0` | Ignores reads in a branch that never runs. |
| `PERRY_FACTS_HARD_KEEPS_CHAIN` | `0` | Keeps the prototype of an array, date or error known after a hard change. |
| `PERRY_FACTS_HELD_LENGTHS` | `0` | Keeps an array length in a register between reads. |
| `PERRY_FACTS_IDX_MEMBER` | `0` | Uses the result of `indexOf` to know that a value is in an array. |
| `PERRY_FACTS_IF_ASSIGN` | `0` | Narrows a variable that the test of an `if` assigns. |
| `PERRY_FACTS_IF_COMMA` | `0` | Narrows after a test with a comma. |
| `PERRY_FACTS_INBOUNDS_READ` | `0` | Knows reads that are inside an array. |
| `PERRY_FACTS_INBOUNDS_STORE` | `0` | Knows writes that leave no hole in an array. |
| `PERRY_FACTS_INSTANCE_NODES` | `0` | Joins what is known about a variable from every call of its function. |
| `PERRY_FACTS_INT32_READS` | `0` | Knows element reads that give a 32-bit integer. |
| `PERRY_FACTS_INT_BOUNDS` | `0` | Rounds ranges past 2^53 as numbers do; off is wrong. |
| `PERRY_FACTS_INT_DEMAND` | `0` | Finds where an integer is worth more than a double. |
| `PERRY_FACTS_INT_RANGES` | `0` | Knows the range of integers. |
| `PERRY_FACTS_INT_WEBS` | `0` | Chooses integer or double for variables that flow into each other together. |
| `PERRY_FACTS_ISET` | `0` | Shares one entry for all functions of a built-in namespace, which saves work. |
| `PERRY_FACTS_ITERPROTO` | `0` | Knows names that built-in iterators do not have. |
| `PERRY_FACTS_KEY_SIGN` | `0` | Knows index values that are not negative. |
| `PERRY_FACTS_LAZYDST` | `0` | Makes helper nodes of the analysis only when a value reaches them. |
| `PERRY_FACTS_LEAVING_WRITES` | `0` | Ignores a write in a branch that leaves the function. |
| `PERRY_FACTS_LEN_U32` | `0` | Knows that an array length is below 2^32. |
| `PERRY_FACTS_LITACCKEY` | `0` | Knows a computed getter name in an object literal. |
| `PERRY_FACTS_LITPOS` | `0` | Knows each element of an array literal by its place. |
| `PERRY_FACTS_LOADREGION` | `0` | Knows where an error thrown by a getter goes. |
| `PERRY_FACTS_MAP_VALUES` | `0` | Keeps the values of a `Map` apart from its keys. |
| `PERRY_FACTS_NAMED_LENGTHS` | `0` | Knows an array length kept in a variable. |
| `PERRY_FACTS_NATIVE_EXTERN` | `0` | Knows that a native function with number arguments touches no object. |
| `PERRY_FACTS_NEWTFN` | `0` | Knows the `new.target` that `Reflect.construct` passes. |
| `PERRY_FACTS_NOT_INSTANCE` | `0` | Uses a failed `instanceof`. |
| `PERRY_FACTS_OBS_ALL` | `0` | Lets shared code see every object that can reach it; off is wrong. |
| `PERRY_FACTS_OBS_BIRTH` | `0` | Lets shared code see an object after it was created; off is wrong. |
| `PERRY_FACTS_OFFERED` | `0` | Remembers sets of objects already passed on, which saves work. |
| `PERRY_FACTS_OWNLESS` | `0` | Knows names that `RegExp` and `URL` objects do not have. |
| `PERRY_FACTS_PAIR_PARTNERS` | `0` | Lets a number that may be `undefined` be an integer. |
| `PERRY_FACTS_PARAM_ENTRY` | `0` | Narrows a parameter from the start of its function. |
| `PERRY_FACTS_PSYM` | `0` | Knows that built-in prototypes do not hold a symbol that the program made. |
| `PERRY_FACTS_QUIET_SITES` | `0` | Knows operations that run no program code. |
| `PERRY_FACTS_QUIET_STRINGS` | `0` | Knows the same for operations on strings. |
| `PERRY_FACTS_REACH_FOLDS` | `0` | Counts a method that shares its name with a built-in as reachable. |
| `PERRY_FACTS_REACH_GEN_MEMBERS` | `0` | Counts the members of generators as reachable where they are used. |
| `PERRY_FACTS_REACH_HELD_KEYS` | `0` | Counts the functions that built-in objects hold as reachable. |
| `PERRY_FACTS_REACH_ITER_CLOSE` | `0` | Counts the `return` method of an iterator as reachable. |
| `PERRY_FACTS_REACH_JSON_REPLACER` | `0` | Counts the replacer of `JSON.stringify` as reachable. |
| `PERRY_FACTS_REACH_NEW_TARGET` | `0` | Counts what `Reflect.construct` can create as reachable. |
| `PERRY_FACTS_REACH_PROTO_ACCESSORS` | `0` | Counts accessors on prototypes as reachable. |
| `PERRY_FACTS_REACH_SPREAD_ARGS` | `0` | Counts functions passed by spread arguments as reachable. |
| `PERRY_FACTS_REACH_STEP_DONE` | `0` | Counts the `done` getter of an iterator result as reachable. |
| `PERRY_FACTS_REACH_THENABLE` | `0` | Counts the `then` method of any object as reachable. |
| `PERRY_FACTS_RECORD_SIGNATURES` | `0` | Lets a typed call pass a small object as plain values. |
| `PERRY_FACTS_RFAM` | `0` | Shares one entry for all members of a built-in, which saves work. |
| `PERRY_FACTS_RXMATCHALL` | `0` | Knows what `matchAll` returns. |
| `PERRY_FACTS_SITE_ARR_REPS` | `0` | Knows the element type of an array where it is used. |
| `PERRY_FACTS_SLICE_BIRTHS` | `0` | Knows that `slice` returns a plain array. |
| `PERRY_FACTS_SPAWN` | `0` | Knows what the functions of `child_process` do. |
| `PERRY_FACTS_STDOUTCHAIN` | `0` | Knows the members of `process.stdout` and `process.stderr`. |
| `PERRY_FACTS_STMT_COMMA` | `0` | Sees each write in a statement with commas. |
| `PERRY_FACTS_STRING_CALL` | `0` | Knows which texts `String(x)` can return. |
| `PERRY_FACTS_STRRX` | `0` | Knows the regular expression that a string method creates. |
| `PERRY_FACTS_SUM_GUARD` | `0` | Uses a comparison of a sum to limit its parts. |
| `PERRY_FACTS_SWITCH_TOTAL` | `0` | Knows a `switch` that covers every value. |
| `PERRY_FACTS_SYMCHAIN` | `0` | Follows the prototype chain for a symbol key. |
| `PERRY_FACTS_SYMDEF` | `0` | Knows a property defined under a known symbol. |
| `PERRY_FACTS_TA_ELEMENTS` | `0` | Knows the element type of a typed array where it is used. |
| `PERRY_FACTS_TA_SLICE_OWNER` | `0` | Knows that a typed-array `slice` owns its memory. |
| `PERRY_FACTS_THROWEXT` | `0` | Knows which `catch` an error from a callback can reach. |
| `PERRY_FACTS_TOINT_USES` | `0` | Knows variables that are only used as 32-bit integers. |
| `PERRY_FACTS_TRIP_BOUND` | `0` | Limits a counter by the number of rounds of its loop. |
| `PERRY_FACTS_TYPED_ARRAY_SITES` | `0` | Proves that a value is a typed array instead of trusting its annotation. |
| `PERRY_FACTS_TYPED_SIGNATURES` | `0` | Gives functions typed parameters and results. |
| `PERRY_FACTS_TYPEOF_CALL` | `0` | Uses `typeof x === "function"`. |
| `PERRY_FACTS_TYPEOF_KINDS` | `0` | Knows which types a `typeof` can see. |
| `PERRY_FACTS_TYPEOF_OBJECT` | `0` | Uses `typeof x === "object"`. |
| `PERRY_FACTS_U8OWN` | `0` | Knows properties defined under a computed key. |
| `PERRY_FACTS_URLFRESH` | `0` | Knows that `new URL` returns a new object. |
| `PERRY_FACTS_VAR_INIT` | `0` | Knows a `var` that is always set before it is read. |
| `PERRY_FACTS_VERSION_RELAY` | `0` | Keeps a number range exact after an assignment. |
| `PERRY_FACTS_WEBS` | `0` off, `count` counts only (on) | Treats each assignment of a variable as its own version. |
| `PERRY_FACTS_WIDE_KEYS` | `0` | Knows index values above 2^31. |
| `PERRY_FACTS_WIDE_RUNGS` | `0` | Uses finer steps for ranges above 2^32. |
| `PERRY_FACTS_WORKERVAL` | `0` | Knows `new Worker` when the class comes from a variable. |
| `PERRY_FACTS_WRAP_GETTER` | `0` | Knows names that `DataView` and `ArrayBuffer` do not have. |
| `PERRY_FACTS_WRAPPROTO` | `0` | Knows the prototype of a wrapped primitive. |
| `PERRY_FACTS_ZERO_SIGN` | `0` | Allows a range when only the sign of a zero is unknown. |
| `PERRY_LIST_BIRTH_CAPACITY` | `0` off, or a number of elements | Reserves room in a new array from its proven use. |
| `PERRY_NS_PAIRS` | `0` | Treats a call of a namespace member, such as `Math.abs`, as a call of that member. |
| `PERRY_REST_CAPACITY` | `0` | Reserves room in arrays of 32-bit integers. |
| `PERRY_REST_ELEMS` | `0` | Stores array elements as 32-bit integers. |
| `PERRY_REST_FIELDS` | `0` | Stores fields as 32-bit integers. |
| `PERRY_REST_PUSH_FILL` | `0` | Uses that storage for arrays filled by `push`. |

## Code generation: tools

| Variable | Values | What it does |
|---|---|---|
| `PERRY_SAVE_LL` | directory | Writes the LLVM text of every module here. |
| `PERRY_LLVM_KEEP_IR` | `1` | Keeps the temporary LLVM files. |
| `PERRY_LLVM_DIFF_DIR` | directory | Writes both versions here when `PERRY_LLVM_INPROCESS=diff` finds a difference. |
| `PERRY_LLVM_INPROCESS` | `0`, `1`, `native`, `diff` (chosen by size) | Selects whether LLVM runs inside Perry or as a separate program, or compares the two. |
| `PERRY_DIALECT_DUMP` | directory | Writes a function here that LLVM rejects. |
| `PERRY_LL_RS4GC_MAX_INSTRS` | number | Limits the size of a function that LLVM prepares for the collector. |
| `PERRY_DEBUG_ASM_MAP` | `1` | Makes a debug build take the way through assembly text. |
| `PERRY_DEBUG_INIT` | `1` | Prints the name of each module before it runs. |
| `PERRY_ALLOW_PARTIAL_CODEGEN` | `1` | Links although a module failed to compile, with empty code in its place. |
| `PERRY_ENTRY_SYMBOL` | name (`main`) | Sets the name of the start function. |
| `PERRY_CODEGEN_UNITS` | number (by size) | Sets into how many parts a module is split for LLVM. |
| `PERRY_CODEGEN_UNIT_SIZE` | functions (6000) | Sets how many functions one part should have. |
| `PERRY_CODEGEN_UNIT_BYTES` | bytes | Sets how much LLVM text one part should have. |
| `PERRY_CODEGEN_UNIT_JOBS` | number (by cores) | Sets how many parts compile at once. |
| `PERRY_CODEGEN_UNIT_MAP` | directory | Writes which function is in which part. |
| `PERRY_CODEGEN_UNIT_TIMINGS` | `1` | Prints the time of each part. |
| `PERRY_CODEGEN_MEMORY_TRACE` | `1` | Prints the highest memory use of each module and part. |
| `PERRY_MODULE_JOBS` | number (by cores) | Sets how many modules compile at once. |
| `PERRY_LOWERING_JOBS` | number | Sets how many functions of a module are prepared at once; `1` does them in order. |
| `PERRY_STRING_INIT_CHUNK_SIZE` | number | Sets how many strings one start function creates. |
| `PERRY_NATIVE_REPS` | `1` | Writes how each value of the program is stored. |
| `PERRY_NATIVE_REPS_DIR` | directory | Writes that report here. |
| `PERRY_NATIVE_REPS_ALL_TYPED_CLONE_REJECTIONS` | `1` | Adds every function that got no typed copy, with the reason. |
| `PERRY_VERIFY_NATIVE_REGIONS` | `1` | Checks those reports after code generation; the same as `--verify-native-regions`. |
| `PERRY_STATEPOINT_REPORT` | `1` or `text`, `json` | Reports what the collector has to track at each call; `--statepoint-report` sets it. |
| `PERRY_REPSEL_DEBUG` | `1` | Prints which functions got a specialized copy. |
| `PERRY_SIG_DIAG` | `1` | Prints whether each method got a typed signature. |
| `PERRY_SITE_STATS` | `1` | Prints the kind of each property read. |
| `PERRY_METHOD_SITE_DIAG` | `1` | Prints how each array method call is compiled. |
| `PERRY_ARRAY_BASE_DIAG` | `1` | Prints where an array address or length is kept in a register. |
| `PERRY_REGION_DIAG` | `1` | Prints which loops share one type check. |
| `PERRY_REST_DIAG` | `1` | Prints how each access to an array of 32-bit integers is compiled. |
| `PERRY_TA_HOLD_DIAG` | `1` | Prints which typed arrays keep their address over a loop. |
| `PERRY_LOOP_NOPOLL_DIAG` | `1` | Prints which loops got a copy without a collector check. |
| `PERRY_LOOP_POLL_DIAG` | `1` | Prints which loops need no collector check. |
| `PERRY_PACKED_LOOP_TRACE` | `1` | Prints which loops over arrays got a fast copy. |
| `PERRY_SEGVIEW_DIAG` | `1` | Prints which `Intl.Segmenter` loops avoid the segment objects. |
| `PERRY_IOM_DUMP` | `1` | Prints which variables are kept as an integer with a mark for "missing". |
| `PERRY_ISUM_DUMP` | `1`, `2` (off) | Prints which sums are computed as integers; `2` also prints the others. |
| `PERRY_INLINE_PAYS_DIAG` | `1` | Prints the decision for each call that may be inlined. |
| `PERRY_INLINE_FRAMES_STATS` | `1` | Prints the size of the tables for inlined stack frames. |
| `PERRY_LAYOUT_REPORT` | `1`, `2` (off) | Prints how the object layouts were chosen. |
| `PERRY_OUTLINE_ENTRY_REPORT` | `1` | Prints how the top-level code of a module was split. |
| `PERRY_DEFINITE_INIT_TRACE` | `1` | Prints which variables are always set before they are read. |
| `PERRY_TYPED_LOCALS_TRACE` | `1` | Prints which variables are always strings or numbers. |
| `PERRY_STORE_ARM_DIAG` | `1` | Prints how each array write is compiled. |
| `PERRY_STORE_CENSUS` | `1` | Makes the program count its writes by kind; set it when you compile. |
| `PERRY_RECV_ROUTE_COUNT` | `1` | Makes the program count how it checks receivers; set it when you compile. |
| `PERRY_LIFE_CENSUS` | file | Writes where each object is created and whether it leaves its function. |
| `PERRY_LIFE_MEASURE` | `1` | Makes the program measure how long objects live; set it when you compile. |
| `PERRY_SPLIT_REPORT` | `1` | Prints which large functions were split. |
| `PERRY_SPLIT_DUMP` | `1` | Prints the parts of a split function. |
| `PERRY_SPLIT_DUMP_REGION` | function name | Prints one part. |
| `PERRY_SPLIT_MIN_NODES` | number (4000) | Splits functions above this size. |
| `PERRY_SPLIT_TARGET_NODES` | number | Sets the size of one part. |
| `PERRY_SPLIT_CHUNK_MIN_NODES` | number | Sets the smallest run of statements that becomes a part. |
| `PERRY_SPLIT_GUARD_NODES` | number | Sets the smallest `typeof` branch that becomes a part. |
| `PERRY_SPLIT_MAX_CAPTURES` | number | Limits how many outer variables a part may use. |
| `PERRY_SPLIT_MAX_REGIONS` | number (no limit) | Limits how many parts are made, to find a fault. |
| `PERRY_SPLIT_CLOSURES` | `1` | Also makes parts that share changing variables; known to be wrong for some programs. |
| `PERRY_REGION_NODES_PER_BARE` | number (16) | Limits how much code a shared type check may copy. |
| `PERRY_SPECIALIZED_ABI_MAX` | number (64) | Limits the specialized functions per module. |
| `PERRY_GUARDED_PREINLINE_MAX_IR_BYTES` | bytes | Limits the size of a small function that is inlined early. |
| `PERRY_INLINE_HOT_SMALL_CAP` | statements | Sets the largest function that gets a hint to be inlined. |
| `PERRY_INLINE_HOT_SMALL_MAX_SITES` | number | Sets how many callers such a function may have. |
| `PERRY_INLINE_HOT_SMALL_THRESHOLD` | number | Sets how much LLVM may inline for that hint. |
| `PERRY_INLINE_PAYS_MAX` | instructions | Sets the largest function that is inlined in a hot loop. |
| `PERRY_INLINE_PAYS_LOOP` | instructions | Sets how large a hot loop may become by that. |
| `PERRY_INLINE_PAYS_BUDGET` | thousandths of the program | Limits the code that inlining adds. |
| `PERRY_INLINE_PAYS_FLOOR` | instructions | Sets how much code inlining may add in a small program. |
| `PERRY_LAYOUT_LATE_BUDGET` | number (8) | Limits how many fields a shared layout may add to those of the constructor. |
| `PERRY_LAYOUT_LATE_EVIDENCE` | number | Sets how many keys two layouts must share to be joined. |
| `PERRY_OUTLINE_ENTRY_CHUNK_STMTS` | statements | Sets the size of one part of split top-level code. |
| `PERRY_FULL_OUTLINE_IC_MIN_FUNCS` | functions | Sets from which module size property access is compiled as a call. |
| `PERRY_ASSERT_CAPTURE_CELLS` | `1` | Checks each shared variable when a closure is created. |
| `PERRY_PROBE_VERIFY` | `1` | Checks each fast field access against the full lookup; set it when you compile and when you run. |
| `PERRY_CHECK_CONTRACTS` | `1` | Makes the program check the assumptions that compiled code rests on. |
| `PERRY_VERIFY_FACTS` | `1` | Makes the program check each fact of the analysis that its code uses. |
| `PERRY_VERIFY_FACTS_LIFE_EVERY` | number (4096) | Checks the end of every n-th object. |
| `PERRY_VERIFY_ZERO_SIGN_REPORT` | `1` | Prints how many claims about `-0` such a build checks. |
| `PERRY_SEED_IMAGE_VERIFY` | `1` | Makes the program check the object shapes stored in the binary. |
| `PERRY_COLD_ARM_SABOTAGE` | `invert` | Marks the wrong side of a branch as likely, to prove that a test finds it. |
| `PERRY_DEFINITE_INIT_SABOTAGE` | names of checks, separated by commas | Skips checks of `PERRY_DEFINITE_INIT`, to prove that a test finds it. |
| `PERRY_FAMILY_SLOT_SABOTAGE` | `1` | Describes a layout wrongly, to prove that `PERRY_PROBE_VERIFY` finds it. |
| `PERRY_INT_CMP_SABOTAGE` | `unsigned`, `bounds` | Compiles integer comparisons wrongly, to prove that a test finds it. |
| `PERRY_RECEIVER_COLD_ARM_SABOTAGE` | name of a step, such as `handle` | Leaves a stale address after a rare branch, to prove that a test finds it. |
| `PERRY_TA_HOLD_SABOTAGE` | `1` | Does not refresh a kept address after a call, to prove that a test finds it. |
| `PERRY_TA_RESOLVE_SABOTAGE` | rule name | Breaks one rule of `PERRY_TA_RESOLVE`, to prove that a test finds it. |
| `PERRY_TA_VIEW_NULLISH_SABOTAGE` | `1` | Leaves out a check for `null`, to prove that a test finds it. |
| `PERRY_GROWING_STRINGS` | `1` | Uses the string form for text that grows from a small size on, to test it; set it when you compile and when you run. |
| `PERRY_TYPED_FEEDBACK` | `1` | Records which types the program meets; set it when you compile and when you run. |
| `PERRY_TYPED_FEEDBACK_TRACE` | file | Writes those records here. |
| `PERRY_SNAP_IMAGE_LIST_PAST_STOPS` | file | Writes the values that keep the start state out of the binary. |
| `PERRY_SNAP_CENSUS` | `1` | Compiles a program that can take a census of its start state. |
| `PERRY_CTEVAL_NO_GATE` | `1` | Runs start code at compile time without its safety check, for the tests of that check. |

## Code generation: switches

| Variable | Values | What it does |
|---|---|---|
| `PERRY_ADD_NUMBER` | `0` | Adds a number and an element that may be missing without a type test. |
| `PERRY_AGENT_PTR_ACCESS` | `call` (direct) | Reaches the data of the current thread directly and not by a call. |
| `PERRY_ANNOTATION_RECEIVER_TESTS` | `0` | Checks a value whose type is only annotated; off can crash the program. |
| `PERRY_ATOMICS_I32` | `0` | Uses integers for `Atomics` on 32-bit arrays. |
| `PERRY_ATOMICS_INLINE` | `0` | Compiles `Atomics` calls to processor instructions. |
| `PERRY_ATOMICS_REGION` | `0` | Checks the array of `Atomics` calls once per loop. |
| `PERRY_BIRTH_IMAGE` | `0` | Creates an object with all its fields in one step. |
| `PERRY_BOX_CAPTURE_ENTRY_CELLS` | `0` | Finds a shared variable once per closure call. |
| `PERRY_BYTE_STORE_TONUMBER` | `0` | Converts a value stored into a byte array as JavaScript requires; off is wrong. |
| `PERRY_BYTE_VIEW_LOOP` | `0` | Compiles loops over bytes without a check per byte. |
| `PERRY_CALL_DEVIRT` | `0` | Calls a function directly when a variable can hold only that one. |
| `PERRY_CALLEE_BINDING_RESOLUTION` | `0` | Finds the function that a loop calls once before the loop. |
| `PERRY_CANONICAL_I32_LOCALS` | `0` | Keeps a variable as a 32-bit integer only. |
| `PERRY_CANONICAL_STR_LOCALS` | `0` | Keeps a variable as a string address only. |
| `PERRY_CLASS_FIELD_UPDATE` | `0` | Compiles `this.x++` without a call. |
| `PERRY_CODEGEN_UNIT_LOCALITY` | `0` | Puts a function and its caller into the same part. |
| `PERRY_COLD_PATHS` | `0` | Tells LLVM which branches are rare. |
| `PERRY_COLLECTION_RECEIVER_TESTS` | `0` | Checks that an annotated `Map` or `Set` is one. |
| `PERRY_COLLECTION_UNFOLDED_TESTS` | `0` | Does the same for calls through a field. |
| `PERRY_CONCAT_SITE_CACHE` | `0` | Remembers the last result of a string concatenation. |
| `PERRY_CONST_ARRAY_DESCRIPTOR` | `0` | Stores a large constant array as data. |
| `PERRY_CTEVAL` | `0` off, `1` with reports (on) | Runs start code of modules at compile time and stores the result. |
| `PERRY_DEFINITE_INIT` | `0` | Knows variables that are always set before they are read. |
| `PERRY_DISABLE_BUFFER_FAST_PATH` | `1` turns it off (on) | Reads and writes `Buffer` and `Uint8Array` directly; the same as `--disable-buffer-fast-path`. |
| `PERRY_DV_BIGINT` | `0` | Compiles 64-bit `DataView` access without a call. |
| `PERRY_DV_LANE` | `0` | Uses the integer of a `DataView` read directly. |
| `PERRY_DYNAMIC_ADD_PAIR_GUARD` | `0` | Checks both sides of an untyped `+` for numbers first. |
| `PERRY_EXACT_SUM` | `0` | Computes a sum of integers as integers. |
| `PERRY_FACTS_ARRAY_BASE` | `0` | Keeps the address of an array in a field over a loop. |
| `PERRY_FACTS_ARRAY_STORE` | `0` | Writes into a proven array directly. |
| `PERRY_FACTS_ARRAY_TIER` | `0` | Reads from a proven array directly. |
| `PERRY_FACTS_BOUNDED_LOOPS` | `0` | Leaves out the collector check in a short loop without calls. |
| `PERRY_FACTS_COLD` | `0` | Compiles functions that seem never to run for size. |
| `PERRY_FACTS_CONST_LENGTH` | `0` | Replaces the length of an array that never changes with a number. |
| `PERRY_FACTS_DIRECT_NUMBER_CALLS` | `0` | Knows that a direct call returns a number. |
| `PERRY_FACTS_ELIDE_TA` | `0` | Leaves out the type check of a typed array in a field. |
| `PERRY_FACTS_FN_BASES` | `0` | Keeps the address of an array in a field over a whole method. |
| `PERRY_FACTS_INT32_LOCALS` | `0` | Keeps proven variables as 32-bit integers. |
| `PERRY_FACTS_INT64_LOCALS` | `0` | Keeps proven variables as 64-bit integers. |
| `PERRY_FACTS_INT_CELLS` | `0` | Keeps proven shared variables as integers. |
| `PERRY_FACTS_LITERAL_STRINGS` | `0` | Stores a constant string in a field without a collector note. |
| `PERRY_FACTS_LOCAL_RANGES` | `0` | Uses the proven range of a variable. |
| `PERRY_FACTS_NUM_UNDEF_LOCALS` | `0` | Knows variables that hold a number or `undefined`. |
| `PERRY_FACTS_NUMBER_BIRTHS` | `0` | Creates objects with number fields without a check per field. |
| `PERRY_FACTS_NUMBER_CELLS` | `0` | Knows shared variables that hold only numbers. |
| `PERRY_FACTS_NUMBER_GLOBALS` | `0` | Knows module variables that hold only numbers. |
| `PERRY_FACTS_NUMBER_LOCALS` | `0` | Knows variables that hold only numbers; off also turns off the three rules above. |
| `PERRY_FACTS_SITE_ARGS` | `0` | Uses the range of the arguments at a call. |
| `PERRY_FACTS_WALK_INDEXED` | `0` | Reads a constant array of numbers in a loop directly. |
| `PERRY_FULL_OUTLINE_IC` | `1` on, `0` off (on for very large modules) | Compiles property access as a call, which makes the code smaller. |
| `PERRY_GC_MOVING_LOOP_POLLS` | `0` | Lets the collector run inside a loop. |
| `PERRY_GC_SAFEPOINT_ONLY` | `1` | Lets the collector start at marked places only; an experiment. |
| `PERRY_GUARDED_ARITH` | `0` | Checks for numbers before untyped arithmetic. |
| `PERRY_I32_SLOT_COMPARE` | `0` | Compares two integer variables as integers. |
| `PERRY_IMUL_EXACT` | `0` | Uses the result of `Math.imul` as an integer. |
| `PERRY_INDEX_RAW_I32` | `0` | Passes an index as a 32-bit integer. |
| `PERRY_INERT_MATH` | `0` | Knows that `Math` functions on numbers run no program code. |
| `PERRY_INLINE_CTOR` | `0` | Puts a constructor into its caller. |
| `PERRY_INLINE_FRAMES` | `0` | Shows inlined functions in the stack of an error. |
| `PERRY_INLINE_HOT_SMALL` | `0` | Asks LLVM to inline small functions that a loop calls. |
| `PERRY_INLINE_HOT_TLS` | `0` | Reads the data of the current thread without a call. |
| `PERRY_INLINE_NEW` | `0` | Creates an object without a call. |
| `PERRY_INLINE_NONBIGINT_BITWISE` | `0` | Compiles untyped bit operations with a check for BigInt first. |
| `PERRY_INLINE_PAYS` | `all`, `single` (where it pays) | Inlines a call where that makes a hot loop faster; `all` takes every call, `single` only functions with one caller. |
| `PERRY_INT32_OPERANDS` | `0` | Computes bit operations on proven integers as integers. |
| `PERRY_INT32_SHADOWS` | `0` | Converts a variable to an integer once for all its bit operations. |
| `PERRY_INT_ADD` | `0` | Adds elements that may be missing as integers. |
| `PERRY_INT_ARG` | `0` | Passes an integer that may be `undefined` in an integer register. |
| `PERRY_INT_CMP_BRANCH` | `0` | Branches directly on the comparison of an element. |
| `PERRY_INT_CMP_RANGED` | `0` | Compares an element with a variable of known range as integers. |
| `PERRY_INT_OR_MISS` | `0` | Keeps an element that may be missing as an integer. |
| `PERRY_INT_PRODUCTS` | `0` | Compares products of integers as integers. |
| `PERRY_INT_RANGE_EXACT` | `0` | Computes ranges with the rules of numbers. |
| `PERRY_INT_TWIN` | `0` | Keeps an element as an integer too when a loop uses it as a limit. |
| `PERRY_INT_VALUED_LOCALS` | `0` | Finds variables that hold only integers from typed arrays. |
| `PERRY_IOM_FACTS` | `0` | Uses the analysis for elements that may be missing. |
| `PERRY_IOM_KEYS` | `0` | Uses such an element as an index. |
| `PERRY_IOM_VALUE_READS` | `0` | Keeps such an element as an integer although it is also used as a value. |
| `PERRY_JSCVT` | `0` | Uses the ARM instruction that converts a number to an integer as JavaScript does. |
| `PERRY_LAYOUT_DESCS` | `0` | Stores a description of the object layouts in the binary. |
| `PERRY_LAYOUT_FAMILIES` | `0` | Gives classes with common fields a common layout. |
| `PERRY_LAYOUT_READS` | `0` | Orders fields so that one read works for several classes. |
| `PERRY_LAYOUT_VARIANTS` | `0` | Gives objects of one class different layouts by where they are created. |
| `PERRY_LEAF_STACK_GUARD` | `0` | Leaves out the stack check in a function that calls nothing. |
| `PERRY_LITERAL_ARRAY_WRITE_CHECK` | `0` | Looks at later writes before it treats an array literal as numbers; off is wrong. |
| `PERRY_LL_SIZE_OPT` | `0` | Compiles the program for size (`-Os`); `0` compiles it for speed (`-O3`). |
| `PERRY_LOOP_BISECT_BOUND` | `0` | Counts the rounds of a binary search by its limit. |
| `PERRY_LOOP_NOPOLL` | `0` | Makes a copy of a loop without a collector check. |
| `PERRY_LOOP_NOPOLL_WHILE` | `0` | Does the same for `while` loops. |
| `PERRY_METHOD_INLINE_PROBE` | `0` | Checks the class of a method call without a call. |
| `PERRY_METHOD_SITE` | `0` | Calls a method through the layout of its object. |
| `PERRY_NAN_BRANCH` | `0` | Uses a branch where a number may be NaN. |
| `PERRY_NOPOLL_DECLARED` | `0` | Uses the array that such a loop copy checked at its start. |
| `PERRY_NUMBER_BY_CONSTRUCTION` | `0` | Knows a sum that starts as a number and stays one. |
| `PERRY_NUMBER_INDEX_SPLIT` | `0` | Checks a number index at the call and not in the function. |
| `PERRY_NUMBER_LOCAL_LOOP` | `0` | Keeps a number in a register over a loop. |
| `PERRY_NUMBER_STORE_ARM` | `0` | Overwrites a number with a number without a collector note. |
| `PERRY_NUMERIC_ADD_BITS` | `0` | Knows that a sum of numbers is a plain number. |
| `PERRY_OBJECT_LITERAL_SHAPE_METHODS` | `0` | Gives an object literal with methods a fixed shape. |
| `PERRY_OUTLINE_ENTRY` | `0` off (large modules only) | Splits the top-level code of a large module. |
| `PERRY_OUTLINE_METHOD_DISPATCH` | `0` | Compiles method calls of very large modules as a call. |
| `PERRY_OWNED_PUSH_ARRAYS` | `0` | Knows an array that only its loop fills. |
| `PERRY_PACKED_LOOP_ABRUPT` | `0` | Allows `break` and `return` in the fast copy of an array loop. |
| `PERRY_PACKED_LOOP_NUMERIC_ACCUMULATOR` | `0` | Keeps the sum of an array loop as a number. |
| `PERRY_PROLOGUE_COST` | `0` | Leaves out needless stack checks at the start of functions. |
| `PERRY_PTR_NUMARRAY_LOCALS` | `0` | Keeps the address of an array of numbers in a variable. |
| `PERRY_PTR_SHAPE_LOCALS` | `0` | Keeps the address of an object of known shape in a variable. |
| `PERRY_PTR_SHAPE_THIS` | `0` | Compiles a copy of a method for a `this` of known shape. |
| `PERRY_PUSH_GROW_INLINE` | `0` | Handles a full array at `push` without the general call. |
| `PERRY_PUSHED_ARRAY_RESERVE` | `0` | Reserves room for the elements that a loop pushes. |
| `PERRY_REALM_TWO_PHASE` | `0` | Creates rarely used built-in objects on first use. |
| `PERRY_RECEIVER_COLD_ARM_REFRESH` | `0` | Finds an address again after a rare branch in a loop. |
| `PERRY_REGION_ADDRESS` | `0` | Tells LLVM that an element address does not overflow. |
| `PERRY_REGION_BISECT` | `0` | Checks the array of a binary search once. |
| `PERRY_REGION_DATA_VIEW` | `0` | Checks a `DataView` once per loop. |
| `PERRY_REGION_DOWN` | `0` | Checks arrays once also for loops that count down. |
| `PERRY_REGION_HEADER` | `0` | Reads the header of an array once per loop. |
| `PERRY_REGION_IMUL` | `0` | Allows `Math.imul` in such a loop. |
| `PERRY_REGION_INT_CMP` | `0` | Compares integers as integers in such a loop. |
| `PERRY_REGION_INT_REP` | `0` | Keeps integers as integers in such a loop. |
| `PERRY_REGION_JOINT` | `0` | Checks several objects of a loop body together. |
| `PERRY_REGION_PAIR` | `0` | Keeps elements that may be missing as integers in such a loop. |
| `PERRY_REGION_PROOF` | `0` | Uses a check from before the loop. |
| `PERRY_REGION_READS` | `0` | Checks the layout of an object once for several reads. |
| `PERRY_REGION_SCALE` | `0` | Allows an index such as `2 * j`. |
| `PERRY_REGION_SPILL` | `0` | Makes a copy of that code for objects with fields outside the object. |
| `PERRY_REGION_SUM` | `0` | Computes sums in such a loop as integers. |
| `PERRY_REGION_VAR` | `0` | Allows a `var` counter. |
| `PERRY_REGION_VIEWS` | `0` | Allows views of an `ArrayBuffer`. |
| `PERRY_REGIONS` | `0` | Checks the layout of the objects of a loop once before it. |
| `PERRY_REP_DEFAULT` | `0` | Compiles `a[k] ?? 0` on an array of numbers without a call. |
| `PERRY_REST_DEFAULT` | `0` | Does the same on an array of 32-bit integers. |
| `PERRY_REST_DEFAULT_NUMBER_KEY` | `0` | Allows any number as the index there. |
| `PERRY_REST_TIERS` | `0` | Reads arrays of 32-bit integers directly. |
| `PERRY_SAB_VIEWS` | `0` | Reads views of a `SharedArrayBuffer` directly. |
| `PERRY_SEGVIEW` | `0` | Goes through text segments without an object for each. |
| `PERRY_SHIFT_COUNT_MASK` | `0` | Limits a shift count to 0 to 31 as JavaScript does; off is wrong. |
| `PERRY_SIG_NUMBER_INDEX` | `0` | Passes a number index to a typed method. |
| `PERRY_SIG_SIGNED_INDEX` | `0` | Passes an index that may be negative to a typed method. |
| `PERRY_SMALL_STRINGS` | `0` | Creates very short strings without a call. |
| `PERRY_SNAP_IMAGE_RUN` | `0` | Uses facts that hold only when the start state is stored in the binary. |
| `PERRY_SPEC_ENTRY_DATA` | `0` | Reads the address of a typed-array argument without a call. |
| `PERRY_SPEC_INLINE` | `0` | Inlines specialized functions. |
| `PERRY_SPEC_PRESERVE_NONE` | `0` | Uses a faster calling convention for specialized functions. |
| `PERRY_SPECIALIZED_ABI` | `0` | Compiles a copy of a function for its proven argument types. |
| `PERRY_SPLIT` | `0` | Splits very large functions, so that LLVM handles them faster. |
| `PERRY_SPLIT_SINK` | `0` | Moves a variable into the part that uses it. |
| `PERRY_SPLIT_TYPED` | `0` | Keeps the types of variables passed between parts. |
| `PERRY_STACK_GUARD_CALL_SITES` | `0` | Moves the stack check to the calls of a function. |
| `PERRY_STACK_GUARD_REGIONS` | `0` | Moves the stack check into the rare branches of a fast loop. |
| `PERRY_STATIC_STORE_BARRIERS` | `0` | Stores a constant string with a shorter collector note. |
| `PERRY_STATIC_STRING_LOWERING` | `0` | Uses the known string type of a value. |
| `PERRY_TA_HOLD` | `0` | Keeps the address of a typed array over a loop. |
| `PERRY_TA_HOLD_COND` | `0` | Allows a call in a branch of that loop. |
| `PERRY_TA_HOLD_CONST` | `0` | Allows `const` variables there. |
| `PERRY_TA_HOLD_EMPTY` | `0` | Uses one shared empty cell there. |
| `PERRY_TA_HOLD_RMW` | `0` | Allows `x[k]++` there. |
| `PERRY_TA_HOLD_SINK` | `0` | Finds the address where it is first needed. |
| `PERRY_TA_INBOUNDS` | `0` | Leaves out the length check for a proven index. |
| `PERRY_TA_INT_LANE` | `0` | Keeps index and value as integers. |
| `PERRY_TA_KEY_EXACT` | `0` | Handles an index that is no integer without a call. |
| `PERRY_TA_KEY_INTEGRAL` | `0` | Converts a proven integer index faster. |
| `PERRY_TA_LANE_UPDATE` | `0` | Keeps the index of `x[k]++` as an integer. |
| `PERRY_TA_LEN_CONST` | `0` | Replaces the length of a fixed typed array with a number. |
| `PERRY_TA_OOB_QUIET` | `0` | Handles an access past the end without a call. |
| `PERRY_TA_PARAM_F64_READ` | `0` | Reads `Float64Array` parameters directly. |
| `PERRY_TA_PLACE_CONST` | `0` | Finds the address of a fixed typed array once. |
| `PERRY_TA_RESOLVE` | `0` | Finds the address of a typed array once per variable. |
| `PERRY_TA_STORE_LANE` | `0` off, `sabotage` breaks it for a test (on) | Stores integers without converting them. |
| `PERRY_TOINT32_LOCAL` | `0` | Keeps a variable that only bit operations read as an integer. |
| `PERRY_TYPED_ARRAY_RMW` | `0` | Compiles `x[k] += v` on a typed array directly. |
| `PERRY_TYPED_LOCALS` | `0` | Finds variables that are always a string or a number. |
| `PERRY_U32_LANE` | `0` | Keeps integers above 2^31 as integers. |
| `PERRY_U8_ARITH` | `0` | Computes values stored into an integer array as integers. |
| `PERRY_U8_ARITH_LOCALS` | `0` | Does the same through variables, `Math.abs` and comparisons. |
| `PERRY_U8_ARITH_MISS_ARM` | `0` | Moves the case of a missing element out of the way. |
| `PERRY_U8_INLINE_READ` | `0` | Reads bytes without a call. |
| `PERRY_UNBOXED_CLASS_FIELDS` | `0` | Uses the known number type of class fields. |
| `PERRY_UNSIGNED_BOUND` | `0` | Checks sign and length of an index in one step. |
| `PERRY_VALUE_RECORD_LANE_FACTS` | `0`, `number` (all) | Sets which facts hold for the parts of an object passed as plain values. |
| `PERRY_WASM_STATIC_RELOC` | `0` | Links WebAssembly programs at fixed addresses. |
| `PERRY_WP_ELEMENT_READS` | `0` | Uses the proof that an element read is in an array. |
| `PERRY_WP_REP_P1` | `0` | Takes the type of variables from the analysis. |
| `PERRY_WP_REP_P2` | `0` | Takes the type of parameters from the analysis. |
| `PERRY_WP_REP_TEMPS` | `0` | Keeps intermediate results as integers. |
| `PERRY_WRITE_BARRIERS` | `0` | Tells the collector about each stored object; off is wrong with the default collector. |

## Garbage collector: tools

| Variable | Values | What it does |
|---|---|---|
| `PERRY_GC_TRACE` | `1` | Prints one JSON line per collection. |
| `PERRY_GC_DIAG` | `1` | Prints messages of the collector. |
| `PERRY_GC_CENSUS` | file | Writes the number and size of living objects by kind. |
| `PERRY_GC_INSTRUMENTS` | `1` | Links the runtime that contains the tools of this list; set it when you compile. |
| `PERRY_GC_SCHEDULE_SEED` | number | Collects at random places that depend on this number, to find a fault again. |
| `PERRY_GC_SCHEDULE_RATE` | share from 0 to 1 | Sets how often that happens. |
| `PERRY_GC_SCHEDULE_ALLOC_KB` | kilobytes | Sets how much must be allocated between two such places. |
| `PERRY_GC_FORCE_EVACUATE` | `1` | Moves every living object in each small collection. |
| `PERRY_GC_PROTECT_FROMSPACE` | `1`, `poison` (off) | Stops the program when it uses an address from which an object has moved; `poison` only overwrites the old place. |
| `PERRY_GC_PROTECT_FROMSPACE_DEPTH` | number | Sets for how many collections such addresses stay blocked. |
| `PERRY_GC_PROTECT_FROMSPACE_HOLDERS` | `1` | Names the objects that still hold such an address. |
| `PERRY_GC_PROTECT_OLD_SWEEP` | `1` | Stops the program when it uses an old object that was freed. |
| `PERRY_GC_POISON_FROMSPACE` | `1` | Overwrites the memory from which objects have moved. |
| `PERRY_GC_FROMSPACE_SCAN` | `1` | Looks for such addresses in the heap after a collection. |
| `PERRY_GC_FROMSPACE_SCAN_ABORT` | `1` | Stops the program when it finds one. |
| `PERRY_GC_SCAN_NATIVE_STACK` | `1` | Looks for such addresses on the stack. |
| `PERRY_GC_SCAN_NATIVE_STACK_ABORT` | `1` | Stops the program when it finds one. |
| `PERRY_GC_VERIFY_ARRAY_HOLES` | `1` | Checks the unused end of each array. |
| `PERRY_GC_VERIFY_EVACUATION` | `1` | Checks that no reference to a moved object is left. |
| `PERRY_GC_VERIFY_MARK` | `1` | Checks that every reachable object was marked. |
| `PERRY_GC_VERIFY_RS_NONFATAL` | `1` | Prints a missing note about an object instead of stopping. |
| `PERRY_GC_NATIVE_SLOT_VERIFY` | `1` | Checks the stack places that the collector knows. |
| `PERRY_GC_STACKMAP_TRACE` | `1` | Prints how the collector reads the stack. |
| `PERRY_GC_STACK_MAP_CROSSCHECK` | `1` | Compares the two tables that describe the stack. |
| `PERRY_GC_STACK_MAP_EAGER` | `1` | Builds both tables at the start. |
| `PERRY_STACKMAP_WALKER` | `fast`, `unwind`, `verify` (`fast`) | Selects how the collector goes through the stack, or compares both ways. |
| `PERRY_GC_INTERP_SAFEPOINTS` | `1` | Lets the collector run inside interpreted code. |
| `PERRY_GC_BLOCK_PERSIST_ALWAYS` | `1` | Runs a step in every collection that is normally skipped. |
| `PERRY_GC_BUDGETED_OLD_RECLAIM` | `1` | Runs every full collection in small steps while the program goes on. |
| `PERRY_GC_MAJOR_PACING_FLOOR_MB` | megabytes | Sets the heap size below which no full collection starts. |
| `PERRY_GC_MAJOR_PACING_GROWTH` | number (2) | Sets how much the heap grows before the next full collection. |
| `PERRY_GC_SCAVENGE_NURSERY_MB` | megabytes | Sets the size of the area for new objects. |
| `PERRY_GC_TENURING_SURVIVALS` | `0` to `3` (chosen while running) | Sets after how many collections an object counts as old. |
| `PERRY_GC_TENURING_SURVIVALS_MAX` | number | Limits that number when the collector chooses it. |
| `PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION` | `1` | Lets a host program supply the heap; an experiment. |
| `PERRY_ALLOC_CENSUS` | file | Writes the number of allocations by kind. |
| `PERRY_ALLOC_SITE_SAMPLE` | bytes | Records which code allocates, once per this many bytes. |
| `PERRY_LIFE_ALLOC` | file | Writes how long sampled objects live. |
| `PERRY_LIFE_ALLOC_SAMPLE` | bytes | Sets how often an object is sampled. |
| `PERRY_LIFE_MEASURE_RATE` | `1` | Measures every object in a `PERRY_LIFE_MEASURE` build. |
| `PERRY_LIFE_MEASURE_SHIFT` | number (0) | Measures fewer objects; each step halves the share. |
| `PERRY_LIFE_REGIONS` | file | Measures which objects die together at the end of a loop or function. |
| `PERRY_LIFE_REGIONS_CONFIRM` | `all` | Confirms every such measurement with a full collection. |
| `PERRY_LIFE_REGIONS_FULL` | `0` (on) | `0` runs no full collection for it. |
| `PERRY_LIFE_REGIONS_RATE` | `1` | Measures every loop and function. |
| `PERRY_LIFE_REGIONS_SHIFT` | number | Fixes the share of the loops and functions it measures. |
| `PERRY_LIFE_REGIONS_WHY` | file | Writes what keeps an object alive that should be dead. |
| `PERRY_LIFE_REGIONS_WHY_N` | number (4) | Sets how many such objects are written per place. |

## Garbage collector: switches

| Variable | Values | What it does |
|---|---|---|
| `PERRY_GEN_GC` | `0` | Collects new objects apart from old ones. |
| `PERRY_GC_ARENA_REBASELINE_ALL` | `0` | Sets the next start point after every kind of collection. |
| `PERRY_GC_IDLE_COMPACT` | `0` | Compacts the heap when the program is idle. |
| `PERRY_GC_IDLE_COMPACT_BLOCKS` | `0` | Chooses whole blocks for that. |
| `PERRY_GC_IDLE_RECLAIM` | `0` | Frees memory when the program is idle. |
| `PERRY_GC_INCREMENTAL` | `0` | Does a full collection in small steps. |
| `PERRY_GC_MALLOC_PURGE` | `0` | Hands free memory back to the system after a collection. |
| `PERRY_GC_MOVING_SAFEPOINT` | `0` | Moves objects between two turns of the event loop. |
| `PERRY_GC_OLD_DEFRAG` | `0` | Compacts old objects. |
| `PERRY_GC_PAGE_CLASS_TABLE` | `0` | Finds the kind of a memory page in a table. |
| `PERRY_GC_PROMOTE_IN_PLACE` | `0` | Makes a full block old without moving its objects. |
| `PERRY_GC_RESTORE_DIRTY_PAGES` | `0` off, `verify` compares (on) | Visits only changed pages after a collection. |
| `PERRY_GC_SCAVENGE` | `0` | Uses the fast way to collect new objects. |
| `PERRY_LAZY_STACK_MAPS` | `0` | Reads the description of the stack only when it is needed. |
| `PERRY_CONSERVATIVE_STACK_SCAN` | `auto`, `1`, `0` (`auto`) | Treats every stack value that looks like an address as one. |

## Runtime: tools

These work only with the instrumented runtime: `cargo test`, or a program compiled with
`PERRY_GC_INSTRUMENTS=1` after `scripts/build_instr_runtime.sh`. A released program does not read
them: `PERRY_REJECTION_DIAG`, `PERRY_MT_PROFILE`, `PERRY_FAMILY_DIAG`, `PERRY_BIGINT_MIX_DIAG`, `PERRY_DEBUG`, `PERRY_DISPATCH_DIAG`, `PERRY_EH_TRACE`, `PERRY_ERROR_STACK_DIAG`, `PERRY_GC_VERIFY_ARRAY_HOLES`, `PERRY_GC_STACKMAP_TRACE`, `PERRY_PLAN_DIAG`, `PERRY_PROBE_DIAG`, `PERRY_THENABLE_VERIFY`, `PERRY_TRACE_ASYNC`, `PERRY_UNCAUGHT_BACKTRACE`, `PERRY_SOURCE_READ_LOG`, `PERRY_GROWING_STRINGS` and `PERRY_ITER_BT`.

| Variable | Values | What it does |
|---|---|---|
| `PERRY_UNCAUGHT_BACKTRACE` | `1` | Adds the native call stack to the report of an uncaught error. |
| `PERRY_REJECTION_DIAG` | `1` | Prints the reason and the native call stack of an unhandled rejection. |
| `PERRY_DEBUG` | `1` | Prints warnings about wrong addresses in boxes and fields. |
| `PERRY_TRACE_THROW` | `1` | Prints each thrown value and the native call stack. |
| `PERRY_TRACE_ASYNC` | `1` | Prints each time an async function continues. |
| `PERRY_TRACE_OBJECT_ARRAY_WRITE_GUARD` | `1` | Prints why a fast write into an array was refused. |
| `PERRY_ERROR_STACK_DIAG` | `1` | Prints how the stack of an error was found. |
| `PERRY_STACK_SYMBOLS` | `1` | Looks up names for the stack of an error with `nm`, which is slow. |
| `PERRY_EH_CHECK` | `1` | Checks at each `catch` that nothing of the skipped frames is left. |
| `PERRY_EH_TRACE` | `1` | Prints each step of finding a `catch`. |
| `PERRY_EH_WALKER` | `off`, `diff`, `stats` (own walker) | Selects how an error finds its `catch`: `off` uses the unwinder of the system, `diff` compares both ways, `stats` counts them. |
| `PERRY_BIGINT_MIX_DIAG` | `1` | Prints the native call stack when a BigInt meets a number. |
| `PERRY_ITER_BT` | `1` | Prints the value and the native call stack of an iterator error. |
| `PERRY_DISPATCH_DIAG` | `1` | Prints each method call that finds no method. |
| `PERRY_BUILTIN_PROTO_TRACE` | `1` | Prints the first change of each built-in prototype. |
| `PERRY_ATTR_DIAG` | file or `1` | Counts property attribute changes. |
| `PERRY_ENUM_DIAG` | file or `1` | Counts how objects are enumerated. |
| `PERRY_RECEIVER_REPR_DIAG` | file or `1` | Counts the kinds of values that property access meets. |
| `PERRY_REGEX_DIAG` | file or `1` | Counts the work of each regular expression. |
| `PERRY_SHAPE_MINT_DIAG` | file or `1` | Counts where new object shapes come from. |
| `PERRY_SHAPE_FACT_AUDIT` | `1` | Counts at exit how object shapes changed. |
| `PERRY_STATIC_SHAPE_CENSUS` | `1` | Prints each request for a shape stored in the binary. |
| `PERRY_FAMILY_DIAG` | `1`, `2`, `3` (off) | Prints at exit how fields of shared layouts were written. |
| `PERRY_PLAN_DIAG` | `1` | Prints the decisions about property access. |
| `PERRY_PROBE_DIAG` | `1` | Prints why a fast property read was not possible. |
| `PERRY_METHOD_SITE_STATS` | `1` | Counts method calls by how they were found. |
| `PERRY_LOOP_STATS` | `1` | Prints counters of the event loop at exit. |
| `PERRY_MT_PROFILE` | `1` | Prints counters of microtasks and timers at exit. |
| `PERRY_TLS_HOT_STATS` | `1` | Prints counters of the fast access to thread data at exit. |
| `PERRY_STRING_PROBE` | `1` | Prints counters of the fast string code at exit. |
| `PERRY_SOURCE_READ_COUNT` | `1` | Counts reads of function source text. |
| `PERRY_SOURCE_READ_LOG` | file | Writes one line for each such read. |
| `PERRY_CONTRACTS_REPORT` | `1` | Prints how many claims a `PERRY_CHECK_CONTRACTS` build loaded. |
| `PERRY_VERIFY_FACTS_LIFE_REPORT` | `1` | Prints how many object ends a `PERRY_VERIFY_FACTS` build checked. |
| `PERRY_CHAIN_IMAGE_VERIFY` | `1` | Checks the stored prototype chains against the real ones. |
| `PERRY_FIELD_REPR_VERIFY` | `1` | Checks how the fields of each object are stored at every collection. |
| `PERRY_THENABLE_VERIFY` | `1` | Checks the fast test for a `then` method against the full one. |
| `PERRY_HANDLE_OFF_MUTATOR_FATAL` | `1` | Stops the program when a native handle is freed on a wrong thread. |
| `PERRY_STREAM_ID_QUARANTINE` | number | Sets how long the number of a closed stream is not used again. |
| `PERRY_P6_DEBUG` | `1` | Prints the steps of HTTP client requests. |
| `PERRY_DETERMINISTIC_NET` | `1` | Answers DNS and UDP inside the process, for tests that must not use the network. |
| `PERRY_DYN_FAST_SCOPE` | `1` | Uses a faster lookup of variables in interpreted code; an experiment. |
| `PERRY_JSON_PATH` | `1` | Prints the first calls that a web stream receives. |
| `PERRY_WASM_TRACE` | `1` | Prints each WebAssembly module, instance and call. |
| `PERRY_WINUI_DIAG` | `1` | Prints how WinUI started. |
| `PERRY_UI_TEST_MODE` | `1` | Runs an app only until its screenshot is taken. |
| `PERRY_UI_SCREENSHOT_PATH` | file | Writes that screenshot here. |
| `PERRY_UI_TEST_EXIT_AFTER_MS` | milliseconds (1000) | Waits this long before the screenshot. |
| `PERRY_E2E_TESTS` | `1` | Runs the container tests that need a container program. |

## Runtime: switches

| Variable | Values | What it does |
|---|---|---|
| `PERRY_ARRAY_SUBCLASS_ELEMENTS` | `0` | Stores the elements of a class that extends `Array` like an array. |
| `PERRY_DYN_NO_PARSE_CACHE` | `1` turns it off (on) | Remembers source text that was parsed at run time. |
| `PERRY_FORIN_LAZY_SHADOW` | `0` | Looks for hidden keys in a `for...in` only when needed. |
| `PERRY_JSON_TAPE` | `0`, `1` (by size) | Reads JSON first into a compact form. |
| `PERRY_LEARNED_INLINE` | `0` | Remembers how many fields the objects of a class get. |
| `PERRY_NET_DEFER_EOF` | `0` | Reports the end of a connection after its last data was handled. |
| `PERRY_SPIN_THROTTLE` | `0` | Waits a little when the event loop turns without work. |
| `PERRY_STRING_FAST_PATHS` | `0` | Uses fast code for short strings. |

## Start state in the binary

Perry can run the start of a program at compile time and store the result in the binary. These variables serve the program run that looks at that state, `scripts/snap_census` and its tests. A row that says "rule" is one check of that run, and `0` skips it.

| Variable | Values | What it does |
|---|---|---|
| `PERRY_CTEVAL_OUT` | file, set by Perry | Writes the results of the start code here and exits. |
| `PERRY_CTEVAL_VERIFY` | `1` | Runs the start code again and compares it with the stored result. |
| `PERRY_SNAP_IMAGE_OUT` | file, set by Perry | Writes the start state here. |
| `PERRY_SNAP_MODE` | `top` | With `top`, assumes that a module that is not stored may read and write everything. |
| `PERRY_SNAP_DYN` | `defer` | With `defer`, does not store a module that makes code at run time. |
| `PERRY_SNAP_D` | file | Names the module starts already known not to be storable, one address per line. |
| `PERRY_SNAP_SKIP` | file | Makes the check run: the module starts named here are not run. |
| `PERRY_SNAP_WD` | file | Names the memory words that the check run leaves out of its comparison. |
| `PERRY_SNAP_POISON` | file | Names the words whose use is an error in the check run. |
| `PERRY_SNAP_TRANSPARENT` | addresses, separated by commas | Names functions that do not count as a reader. |
| `PERRY_SNAP_NOPROTECT` | `1` | Does not protect memory pages. |
| `PERRY_SNAP_MARK` | `1` | Marks what can be reached at the end. |
| `PERRY_SNAP_RSET` | `1` | Counts the writes to stored memory after the start. |
| `PERRY_SNAP_INVENTORY_BEFORE` | number | Compares the state before this module start. |
| `PERRY_SNAP_INVENTORY_LIVE` | `1` | Lists only what is still alive. |
| `PERRY_SNAP_DIGEST_DUMP` | `1` | Writes every word that goes into the checksum. |
| `PERRY_SNAP_RTPC_JS` | `none` | Treats every code address as one of the runtime, to test the rule of `PERRY_SNAP_RTPC`. |
| `PERRY_SNAP_SABOTAGE` | `env` | Breaks the rule for environment variables, to prove that a test finds it. |
| `PERRY_SNAP22_WATCH` | `0` | Rule: inputs are watched while the start code runs. |
| `PERRY_SNAP25` | `0` | Rule: each read of a program argument is recorded by itself. |
| `PERRY_SNAP_BACKING` | `0` | Rule: a shared list of keys is named by its first key, not by who made it. |
| `PERRY_SNAP_CMPLIT` | `0` | Rule: comparing a program argument with a constant records only the answer. |
| `PERRY_SNAP_DKIDS` | `0` | Rule: a module that was started from a skipped module still runs in the check run, in the same order. |
| `PERRY_SNAP_ENV` | `0` | Rule: a module that reads an environment variable may still be stored; the variable is recorded as an input. |
| `PERRY_SNAP_FIRSTUSE` | `0` | Rule: a table that the runtime fills on first use belongs to the runtime, not to the module that asked first. |
| `PERRY_SNAP_GKEY` | `0` | Rule: each property of `globalThis` is tracked by itself, not the whole object. |
| `PERRY_SNAP_HOST` | `0` | Rule: `process.argv` and `process.execPath` may be read only in the entry module, and no stored value may point to them. |
| `PERRY_SNAP_JOBQ` | `0` | Rule: jobs that still wait in the queue are checked. |
| `PERRY_SNAP_KEYNAME` | `0` | Rule: a property key is named by its text, not by its address. |
| `PERRY_SNAP_META` | `0` | Rule: an empty extra record of an object, or its mark as a prototype, is not a change by the program. |
| `PERRY_SNAP_OPENF` | `0` | Rule: functions that are still running at the end are reported. |
| `PERRY_SNAP_PENTRY` | `0` | Rule: a stored module may not depend on what the entry module wrote, nor change what it read. |
| `PERRY_SNAP_PREACH` | `0` | Rule: a module that the entry loads by `import()` or `require` also depends on the inputs read before that. |
| `PERRY_SNAP_Q7` | `0` | Rule: modules loaded by `import()` are checked one by one; with `0` none of them is stored. |
| `PERRY_SNAP_R1` | `0` | Rule: a change of how a value is stored is not a change of the value. |
| `PERRY_SNAP_R2` | `0` | Rule: a shared value that never changes is named by its content. |
| `PERRY_SNAP_R3` | `0` | Rule: a `WeakMap` or `WeakSet` is compared by its entries, not by its storage. |
| `PERRY_SNAP_REALM` | `0` | Rule: a built-in object made on first use belongs to the runtime, not to the module that asked first. |
| `PERRY_SNAP_RTPC` | `0` | Rule: a code address stored in an `Error` must belong to the program, not to the runtime. |
| `PERRY_SNAP_SERIAL` | `0` | Rule: the running number of a prototype is named by its object. |
| `PERRY_SNAP_SLACK` | `0` | Rule: unused room in an object is not compared. |
| `PERRY_SNAP_SLOTOWNER` | `0` | Rule: a global variable belongs to the module that defines it, not to one that imports it. |
| `PERRY_SNAP_STYLE` | `0` | Rule: the question whether the output shows colors records only the answer. |
| `PERRY_SNAP_SYMID` | `0` | Rule: a symbol is named by where it was made, not by its running number. |
| `PERRY_SNAP_TAILSHAPE` | `0` | Rule: the shape number kept by an `arguments` object is named by the shape. |
| `PERRY_SNAP_WDSLOT` | `0` | Rule: a global variable written by a module that is not stored is left out of the comparison. |
| `PERRY_SNAP_WORKER` | `0` | Rule: a start state that notes a running worker is refused. |

## Link and archives: tools

| Variable | Values | What it does |
|---|---|---|
| `PERRY_EXTRA_LINK_ARGS` | arguments, separated by spaces | Adds arguments at the end of every link. |
| `PERRY_LINK_PAD` | object files, separated by spaces | Links these files before the runtime, to move its code in a measurement. |
| `PERRY_LINK_MAP` | file | Writes the map of the linker. |
| `PERRY_FORCE_LINK_RESPONSE_FILE` | `1` | Passes the link arguments in a file, as Windows needs it. |

## Link and archives: switches

| Variable | Values | What it does |
|---|---|---|
| `PERRY_LINK_LLD` | `0`, `1` (on for a debug build) | Links with lld on Linux. |
| `PERRY_HOT_TEXT_ORDER` | `off`, `on` (on where it was measured) | Puts the functions of the runtime that most programs use next to each other. |
| `PERRY_HOT_DATA_ORDER` | `off` (on) | Puts the data of the runtime that most programs use next to each other. |

## Set by Perry or read when Perry itself is built

| Variable | Values | What it does |
|---|---|---|
| `PERRY_DEV_STATE` | file | Where a program under `perry dev` keeps its `State` values between restarts. |
| `PERRY_WORKER_DATA` | JSON | Hands `workerData` to a worker that runs as a process. |
| `PERRY_PROCESS_EXEC_ARGV` | JSON | Hands `process.execArgv` to a forked child. |
| `PERRY_BUILD_COMMIT` | commit | Sets the identity of the runtime in a release. |
| `PERRY_BUILD_GIT_SHA` | commit | Is written into the reports of `PERRY_VERIFY_FACTS`. |
| `PERRY_BUILD_WORKSPACE_ROOT` | directory | The source tree in which this Perry was built. |
| `PERRY_HOST_TRIPLE` | target | The system for which this Perry was built. |
| `PERRY_RUNTIME_BUILD_ID` | hash | The identity of the runtime sources. |
| `PERRY_RUNTIME_TARGET` | target | The system for which this runtime was built. |
| `PERRY_RUNTIME_INSTRUMENTS` | `1` | Builds the runtime with the tools of the collector. |
| `PERRY_RUNTIME_CTEVAL_RUNNER` | `1` | Builds the runtime that runs start code at compile time. |
| `PERRY_TRAP_CLANG` | path | The `clang` that builds the error handling of the runtime. |
| `PERRY_LLD_DIR` | directory (that of LLVM) | Where the build finds the lld for WebAssembly. |
| `PERRY_RELEASE_TAG` | tag | The release from which this Perry downloads its parts. |
| `PERRY_SOURCE_REVISION` | commit | The commit that downloaded parts must match. |
| `PERRY_CLI_UPDATE_PUBLIC_KEYS` | JSON | The keys that sign updates of Perry. |
