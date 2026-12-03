// #11826: a namespace taken before its module's body ran still holds its
// `export * as X` entry: X's namespace exists from linking too, so the entry
// is never `undefined`, before or after the cycle finishes.
import * as nsA from "./fixtures/ns_populate_11826/star_a.ts";
import { later } from "./fixtures/ns_populate_11826/star_b.ts";

console.log("main sees X:", typeof (nsA as any).X, later());
