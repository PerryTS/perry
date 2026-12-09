On the web target, `join()` without an argument separates with a comma in a program that has no `","` literal, where it used string id 0 and printed `xAuthorizationy`. The same default id no longer stands in for the class name of `new` on a built-in without its own lowering, the method name of a native instance call, or the bridge function of a `perry/audio` call (which did nothing), and a string method called through a built-in's static type names a bridge function that exists, with the position `indexOf`, `includes`, `startsWith` or `endsWith` is given. `padStart` and `padEnd` pad with spaces when their fill is `undefined`. (#15832)

`--target web`: `String(o)`, `` `${o}` ``, `"" + o` and `o.toString()` run a `toString`, `valueOf` or `Symbol.toPrimitive` defined on an object literal, in synchronous code and in async bodies, instead of throwing "Cannot convert object to primitive value".

- **`--target web`: `[o].join()` runs `o`'s own `toString`.** Joining an array
  whose element is an object literal with a `toString` or `valueOf` method
  threw `TypeError: Cannot convert object to primitive value`, because the
  host's join cannot call a Perry closure. The join bridge now hands such an
  element to the host as the conversion view `String()` keys already use, joins
  a nested array the same way, and keeps the host's rule that a cyclic
  reference joins as `""`.
