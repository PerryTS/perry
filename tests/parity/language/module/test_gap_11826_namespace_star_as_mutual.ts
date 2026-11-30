// #11826: two modules that re-export each other's namespace. Whichever is
// built first still holds the other's namespace, not `undefined`.
import * as a from "./fixtures/ns_populate_11826/mutual_a.ts";
import * as b from "./fixtures/ns_populate_11826/mutual_b.ts";

const x: any = a;
const y: any = b;
console.log(typeof x.B, typeof y.A, x.B === y, y.A === x, x.B.A.AV, y.A.B.BV);
