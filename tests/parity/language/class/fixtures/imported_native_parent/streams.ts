import { Duplex, Readable, Transform } from "node:stream";

export class Args extends Readable {
  got: string;
  constructor(a: number, b = 7, ...rest: number[]) { super(); this.got = [a, b, rest.join("|")].join(); }
}
export class Counted extends Readable { n: number; constructor() { super(); this.n = arguments.length; } }
export class Options extends Readable { constructor(mark: number) { super({ highWaterMark: mark, objectMode: true }); } }
export class Private extends Duplex {
  #p = 40;
  constructor(add: number) { super(); this.#p += add; }
  get p() { return this.#p; }
}
export class Target extends Transform {
  seen: string;
  same: boolean;
  constructor() { super(); this.seen = new.target.name; this.same = new.target === Target; }
}
export class Replaced extends Readable { constructor() { super(); return { replaced: true } as any; } }
export class Base extends Readable { base: string; constructor(t: string) { super(); this.base = t + " " + new.target.name; } }
export class Below extends Base { mid: string; constructor(t: string) { super(t + "!"); this.mid = this.base + "."; } }
export class BelowField extends Base { mid = this.base + "."; }
export class Implicit extends Readable {}
export class ImplicitField extends Readable { q = 5; }
export const Expression = class extends Readable { z: number; constructor(z: number) { super(); this.z = z; } };
export default class Default extends Duplex { d: number; constructor(d: number) { super(); this.d = d; } }
class Local extends Readable { l: string; constructor(l: string) { super(); this.l = l; } }
export { Local as Alias };

export class Countdown extends Readable {
  left: number;
  constructor(n: number) { super({ objectMode: true }); this.left = n; }
  _read() { this.push(this.left > 0 ? this.left-- : null); }
}
export class Upper extends Transform {
  end_: string;
  constructor(end: string) { super(); this.end_ = end; }
  _transform(chunk: any, _encoding: any, done: any) { done(null, String(chunk).toUpperCase() + this.end_); }
}
