class Cache { m = new Map<any, any>(); get(k: any) { return this.m.get(k); } set(k: any, v: any) { this.m.set(k, v); } }
function mk() {
  class Pool {
    static #cache = new Cache();
    static create(k: any) {
      let p: any = Pool.#cache.get(k);
      if (!p) { p = { name: "pool" + k.n, list: [1, 2, 3] }; Pool.#cache.set(k, p); }
      return p.name.toUpperCase() + p.list.length;
    }
  }
  return Pool;
}
console.log(mk().create({ n: 1 }), mk().create({ n: 2 }));
