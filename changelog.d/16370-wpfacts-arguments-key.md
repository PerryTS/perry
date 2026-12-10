Whole-program facts: a constant-index read `arguments[j]` of a function's own
`arguments` object keys the function's run by argument j exactly as a read of
parameter j does (rule M3 / KEY-ARG), when the object holds argument j alone
(strict code, or no formal at index j) and nothing writes, passes, returns or
captures it. Method calls such as Effect's `Context.Reference(key, options)`,
whose body is `init(arguments[0], arguments[1])`, no longer merge the values
of every call site. `PERRY_FACTS_ARGSKEY=0` turns the rule off.
