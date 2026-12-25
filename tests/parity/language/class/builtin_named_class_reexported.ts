// The same names through a re-export, under a new name, and declared in place.
import { Date, Map, TextDecoder } from "./fixtures/builtin_named_classes_barrel.ts";
import { URL as RegExp, Date as Error } from "./fixtures/builtin_named_classes.ts";
const d = new Date();
const u: Error = new Error();
console.log(d.getTime(), d.toISOString(), d.toLocaleString(), u.toISOString(), u.getTime());
console.log(new RegExp().toJSON(), new RegExp().pathname);
console.log(new Map<string, number>().get("k"), new TextDecoder().decode());
class SubDate extends Date { x = 1; }
class SubError extends Error { y = 2; constructor() { super(); this.y++; } }
console.log(new SubDate().getTime(), new SubDate().x, new SubError().getTime(), new SubError().y);
function local() {
  class URLSearchParams { size = "own"; get(k: string) { return k; } }
  class SubQuery extends URLSearchParams { z = 3; }
  const q = new SubQuery();
  return [q.size, q.get("k"), q.z, new URLSearchParams().get("m")];
}
console.log(local());
// The builtins keep their own methods where no program class takes the name.
const q = new URLSearchParams("a=1");
class RealSet extends Set<number> { w = 4; }
const s = new RealSet(); s.add(1);
console.log(q.get("a"), q.size, s.size, s.w, new globalThis.Date(9).getTime(), new globalThis.URL("http://a/b").pathname);
class RealDate extends globalThis.Date { v = 5; }
console.log(new RealDate(7).getTime(), new RealDate(7).v);
