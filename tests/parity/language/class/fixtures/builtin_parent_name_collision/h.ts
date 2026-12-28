export class H<K, V> extends Map<K, V> {
  #ident = false;
  #bin = false;
  constructor(ifnone?: V) { super(); if (ifnone !== undefined) this.#bin = false; }
  private look(key: K): K {
    if (this.#ident) return key;
    if (typeof key === "string" ? !this.#bin || super.has(key) : true) return key;
    return key;
  }
  override has(key: K): boolean { return super.has(this.look(key)); }
  override get(key: K): V | undefined { return super.get(this.look(key)); }
  override set(key: K, v: V): this { const s = this.look(key); if (s === key && !this.#ident && !super.has(key)) {} return super.set(s, v); }
}
