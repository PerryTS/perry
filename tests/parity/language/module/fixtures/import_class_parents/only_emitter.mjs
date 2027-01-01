import { EventEmitter } from "node:events";

export class Plain extends EventEmitter { own() { return 1; } }
export class Own extends EventEmitter { constructor(...args) { super(...args); this.own = 1; } }
export class Below extends Plain {}
export const Named = class extends EventEmitter {};
export default class extends EventEmitter {}
export const inside = [Plain, Own, Below, Named].map((C) => typeof new C().on).join();
