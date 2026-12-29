- **Inspected strings with a lone surrogate.** A string inside an array, object,
  Map, Set or boxed `String`, or given to `util.inspect`, now escapes a lone
  surrogate as `\ud800`, as Node does. It was printed as U+FFFD (#17149).
