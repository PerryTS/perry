- **`v8.serialize` of an array that holds itself.** `a.push(a)` on a full
  array stores the head from before the growth, which then forwards to the
  grown one. The serializer read that slot as a new array instead of a
  reference to the one it was writing, so `serialize` read a stale length:
  the result was a `RangeError` or a hang, varying from run to run
  (`node-suite/v8/serialize/references-cycles` on Linux). A forwarded array
  head now serializes as its live array.
