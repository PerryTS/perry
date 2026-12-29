import { H } from "./fixtures/builtin_parent_name_collision/h.ts";
import { Map as CM } from "./fixtures/builtin_parent_name_collision/map.ts";
import { Map as NM } from "./fixtures/builtin_parent_name_collision/map_ns.ts";

const c: any = new CM<string, number>();
const b = c.backend;
console.log("b isH", b instanceof H, "proto isH", Object.getPrototypeOf(b) === H.prototype);
try { console.log("b.has", b.has("a")); } catch (e) { console.log("b.has threw", (e as Error).message); }
b.set("k", 1);
console.log("b.get", b.get("k"), "c.get", c.get("k"));

const n: any = new NM<string, number>();
const nb = n.backend;
console.log("ns isH", nb instanceof H, "ns isMap", nb instanceof Map);
try { console.log("ns.has", nb.has("a")); } catch (e) { console.log("ns.has threw", (e as Error).message); }

const h2: any = new H<string, number>();
try { console.log("h2.has", h2.has("a")); } catch (e) { console.log("h2.has threw", (e as Error).message); }
