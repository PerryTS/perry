`crypto.hash()` checks its options in Node's order and throws for an output
encoding it does not know, where it returned a hex digest. `buf.toString()` and
`buf.write()` convert an encoding that is no string as Node does, and a
`utf16le` write leaves out half a code unit. `util.inspect` prints the class,
the null prototype and the tag of a `String`, `Number` or `Boolean` wrapper,
`util.format("%s", date)` prints the date as `inspect` does, and error messages
keep the lone surrogates of the value they quote.
