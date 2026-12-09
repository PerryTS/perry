// Issue #510: calling a method on a primitive whose name doesn't
// resolve on the auto-boxed prototype must throw `TypeError: <expr>
// is not a function`. Followup to #462 (which closed the
// undefined/null property-read case).
//
// Spec behavior (matches Node):
//   "hi".lengt()  → "TypeError: \"hi\".lengt is not a function"
//   (42).foo()    → "TypeError: 42.foo is not a function"
//   true.bar()    → "TypeError: true.bar is not a function"
//
// Property *reads* on primitives (no auto-boxed match) keep
// returning `undefined` — same as Node, which performs prototype
// lookup and yields undefined when the property doesn't exist.
//
// The call site passes its callee as V8 prints it (`s.lengt`), so the
// dispatch catch-all throws Node's message for a primitive receiver.

const s: any = "hello";

// Property *read* on a primitive resolves to undefined per Node's
// auto-boxed prototype lookup. Both Perry and Node print
// "undefined" here.
console.log("read missing on string:", s.lengt);

const n: any = 42;
console.log("read missing on number:", n.foo);

const b: any = true;
console.log("read missing on bool:", b.bar);

console.log("about to throw — last line of stdout");

// The next line throws. Execution stops here.
s.lengt();

console.log("UNREACHABLE — should never print");
