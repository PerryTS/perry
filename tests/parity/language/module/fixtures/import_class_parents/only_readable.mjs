import { Readable } from "node:stream";

export class Plain extends Readable { own() { return 1; } }
export class Own extends Readable { constructor(...args) { super(...args); this.own = 1; } }
export class Below extends Plain {}
export const Named = class extends Readable {};
export default class extends Readable {}
export const inside = [Plain, Own, Below, Named].map((C) => typeof new C().read).join();
