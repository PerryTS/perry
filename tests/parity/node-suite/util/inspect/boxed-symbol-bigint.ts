// A boxed symbol and a boxed bigint show the primitive, then any own keys.
import { inspect } from "node:util";
const boxed = Object(Symbol("z"));
console.log(boxed, Object(Symbol()), Object(Symbol.iterator), Object(1n), Object(-5n));
boxed.k = 1;
console.log(boxed, { boxed }, [Object(2n)]);
console.log(inspect({ get s() { return Object(Symbol("q")); } }, { getters: true }));
