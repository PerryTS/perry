export class Root { r: any; constructor(x: any) { this.r = x; } who() { return this.constructor.name; } }
export class Implicit extends Root {}
export class Implicit2 extends Implicit { f = 5; }
export class Reads { t: any; constructor() { this.t = new.target ? new.target.name : "none"; } }
export class UnderReads extends Reads { constructor() { super(); } }
export class UnderReads2 extends UnderReads {}
export class ArrowReads { t: any; constructor() { this.t = (() => new.target!.name)(); } }
export class FieldReads { t: any = new.target; }
export class Eval { t: any; constructor() { function plain(this: any) { return new.target; } this.t = (plain as any)(); } }
export class MyErr extends Error { code: any; constructor(m: string) { super(m); this.code = 1; this.name = "MyErr"; } }
export class MyArr extends Array<number> { extra = 1; }
export class MyEl extends HTMLish() { z = 3; }
function HTMLish() { return class Mixed { t: any; constructor() { this.t = new.target ? new.target.name : "none"; } }; }
const Mix = (B: any) => class M extends B { m = 1; };
export class Mixed2 extends Mix(Reads) { q = 1; }
export class Relinked extends Root { constructor(x: any) { super(x); } }
export class RelinkedImplicit extends Root {}
export class NewParent { r: any; t: any; constructor(x: any) { this.r = "new" + x; this.t = new.target ? new.target.name : "none"; } }
export function relink() { Object.setPrototypeOf(Relinked, NewParent); Object.setPrototypeOf(RelinkedImplicit, NewParent); }
export class NestedNew { inner: any; constructor(k: any) { this.inner = new k(1); } }
export class DefaultReads { t: any; constructor(x: any = new.target) { this.t = x === undefined ? "none" : x.name ?? x; } }
export class UnderDefault extends DefaultReads { constructor() { super(); } }
