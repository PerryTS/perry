// A boxed symbol and a boxed bigint show the primitive, then any own keys.
import { inspect } from "node:util";
const boxed = Object(Symbol("z"));
console.log(boxed, Object(Symbol()), Object(Symbol.iterator), Object(1n), Object(-5n));
boxed.k = 1;
console.log(boxed, { boxed }, [Object(2n)]);
console.log(inspect({ get s() { return Object(Symbol("q")); } }, { getters: true }));
// Past the depth limit a wrapper still shows its primitive, or its type alone
// when it has own keys.
const text: any = Object("ab");
const tagged: any = Object(5);
text.k = 1;
tagged[Symbol("t")] = 1;
console.log({ a: { b: { n: Object(1), s: Object("s"), t: Object(true), i: Object(1n), y: Object(Symbol("z")) } } });
console.log({ a: { b: { boxed, text, tagged } } });
console.log(inspect({ s: Object("s") }, { depth: 0, showHidden: true }));
