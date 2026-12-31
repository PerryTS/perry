`buf[name] = value` and `buf[name]` with a run-time name on a Node `Buffer` no
longer take the complete `[[Set]]` and `[[Get]]`. A name that the Buffer lacks
and nothing on its prototype chain intercepts is appended to its own
properties, an own value is overwritten in place, and a method is read from its
slot of `Buffer.prototype`. The mock Buffer of mysql2 (each method read, then
shadowed) runs 4 to 5 times as fast.
A write to a function or a Buffer also obeys a property of the prototype that
became read-only or a setter after another key of that prototype was deleted.
