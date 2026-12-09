`console.log` and the other `console.*` methods that print to stdout now write
through `process.stdout.write` when a program has replaced it, as Node's
console does: one call per `console.log` with the formatted line, `this` =
`process.stdout`. An exception from that `write` is swallowed, as in Node,
except a stack overflow, which reaches the caller. They used to print straight
to fd 1 and ignore the override (#15622).
