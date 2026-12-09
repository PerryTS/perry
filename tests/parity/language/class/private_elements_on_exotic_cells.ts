// Private fields and private methods on instances of classes that extend a built-in with its own
// cell kind (Map, Set, Error, Date, Promise). Their instances are not ordinary shaped objects, and
// the private-element holder answered "none" for them, so `class CIMap extends Map { #keys = new ...
class CIMap extends Map<any, any> {
  #keys = new Map<any, any>();
  constructor(items: any[] = []) { super(); for (const [k, v] of items) this.set(k, v); }
  #norm(key: any) { return typeof key === "string" ? key.toLowerCase() : key; }
  get(key: any) { const n = this.#norm(key); return this.#keys.has(n) ? super.get(this.#keys.get(n)) : undefined; }
  set(key: any, val: any) {
    const n = this.#norm(key);
    if (this.#keys.has(n)) super.delete(this.#keys.get(n));
    this.#keys.set(n, key);
    return super.set(key, val);
  }
  static isCI(x: any) { return #keys in x; }
}
const m = new CIMap([["Foo", 1], ["FOO", 2]]);
console.log("map", m.get("foo"), m.size, m instanceof Map, CIMap.isCI(m), CIMap.isCI(new Map()));
console.log("keys", JSON.stringify(Object.keys(m)), JSON.stringify(Object.getOwnPropertyNames(m)));

class TagSet extends Set<any> {
  #tag: string;
  constructor(tag: string) { super(); this.#tag = tag; }
  get #label() { return "<" + this.#tag + ">"; }
  label() { return this.#label + this.size; }
}
const s = new TagSet("t"); s.add(1);
console.log("set", s.label());

class CodedError extends Error {
  #code: number;
  constructor(code: number) { super("e" + code); this.#code = code; }
  #describe() { return this.message + ":" + this.#code; }
  describe() { return this.#describe(); }
}
console.log("error", new CodedError(7).describe());

class Stamp extends Date {
  #n = 3;
  n() { return this.#n; }
}
console.log("date", new Stamp(0).n());

class Brand extends Map<any, any> { #m() { return 5; } call(o: any) { return o.#m(); } }
try { new Brand().call(new Map()); console.log("brand none"); } catch (e) { console.log("brand", (e as Error).constructor.name); }
