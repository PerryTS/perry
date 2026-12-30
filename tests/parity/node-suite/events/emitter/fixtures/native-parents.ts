import { EventEmitter } from "node:events";

export const ks = (o: any) => Reflect.ownKeys(o).map(String).join();
export class Plain extends EventEmitter {
  n = 1;
  o = { q: this.n };
  h = this.on("e", () => {}) === this;
  k = ks(this);
}
export class Written extends Plain {
  constructor(o?: any) { super(o); (this as any).body = Reflect.ownKeys(this).length; }
  p = this.o.q + 1;
}
export class Table extends Map<any, any> { n = this.size; }
export class List extends Array<any> { n = this.length; }
export class Fault extends Error { n = this.message; }
