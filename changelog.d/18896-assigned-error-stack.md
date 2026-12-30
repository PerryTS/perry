`util.inspect` and `console.log` print the `stack` a program wrote to an Error, defined or deleted, as Node does:
`[text]` when it has no frames, the text itself when it has. A `stack` that holds the Error itself prints
`[Circular *1]`.
