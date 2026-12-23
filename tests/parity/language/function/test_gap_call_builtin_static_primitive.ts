// A static of a builtin constructor replaced by a primitive, or by a getter, under a computed key in another module: a later
// call that names the constructor directly sees it (10.1.9.2, 10.1.8.1).
import { get, put } from "./fixtures/builtin_static_store.ts";
const show = (g: () => any) => { try { console.log(g()); } catch (e) { console.log((e as Error).name); } };
put(Array, "from", 5);
put(Promise, "resolve", 5);
get(Number, "isInteger", () => () => "got");
(Date as any).now = null;
show(() => Array.from([1]));
show(() => Array.of(1).length);
show(() => Promise.resolve(1));
show(() => Number.isInteger(1.5));
show(() => Date.now());
show(() => typeof Date.now);
