// Private fields and private methods on instances of classes that extend a native class
// (`http.Agent`). Such an instance is a native handle, not a heap object, and the private-element
// holder answered "none" for it, so `class HttpProxyAgent extends Agent { #m() {} }` (agent-base ...
import * as http from "http";

class Tracked extends http.Agent {
  #n = 1;
  #seen: string[] = [];
  static #made = 0;
  constructor(opts?: any) { super(opts); Tracked.#made++; }
  #bump() { return ++this.#n; }
  get #label() { return "tracked#" + this.#n; }
  visit(host: string) { this.#seen.push(host); return this.#bump(); }
  report() { return this.#label + ":" + this.#seen.join(","); }
  static made() { return Tracked.#made; }
  static is(x: any) { return #n in x; }
}

const a = new Tracked({ keepAlive: true });
const b = new Tracked();
console.log("visit", a.visit("x"), a.visit("y"), b.visit("z"));
console.log("report", a.report(), b.report());
console.log("static", Tracked.made(), Tracked.is(a), Tracked.is(new http.Agent()), Tracked.is({}));
console.log("agent", a instanceof http.Agent, typeof a.destroy);
console.log("keys", JSON.stringify(Object.keys(a).filter((k) => k.startsWith("#"))));
try {
  (Tracked.prototype as any).visit.call(new http.Agent(), "w");
  console.log("brand none");
} catch (e) {
  console.log("brand", (e as Error).constructor.name);
}
a.destroy();
b.destroy();
