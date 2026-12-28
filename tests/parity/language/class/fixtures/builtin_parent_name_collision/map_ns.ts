import * as HM from "./h.ts";
export class Map<K, V> {
  private readonly backend = new HM.H<K, V>();
  private readonly defaultProc?: (key: K) => V;
  constructor(_options: { initialCapacity?: number } | null = null, defaultProc?: (map: Map<K, V>, key: K) => V) {
    if (defaultProc) this.defaultProc = (key) => defaultProc(this, key);
  }
  get(key: K): V | undefined {
    if (this.backend.has(key)) {
      return this.backend.get(key);
    } else if (this.defaultProc) {
      return this.defaultProc(key);
    } else {
      return undefined;
    }
  }
  set(key: K, value: V): V { this.backend.set(key, value); return value; }
}
