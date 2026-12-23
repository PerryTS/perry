// @ts-nocheck
import { IpEv, Pub as Ren } from "./base.ts";
import { Mid } from "./chain.ts";
import { IpEv as Star, IpOther } from "./star.ts";
import { IpEv as Shadowed } from "./shadow.ts";
import { IpW, IpWf, IpLet, IpLate, later } from "./written.ts";
import Dflt from "./dflt.ts";
const show = (n) => [n.who(), String(n.o), n.isNode === true ? "T" : String(n.isNode)].join(":");
class NdPlain extends IpEv { constructor() { super(); this.isNode = true; } }
class NdRen extends Ren { constructor() { super(); this.isNode = true; } }
class NdMid extends Mid { constructor() { super(); this.isNode = true; } }
class NdStar extends Star { constructor() { super(); this.isNode = true; } }
class NdOther extends IpOther { constructor() { super(); this.isNode = true; } }
class NdShadow extends Shadowed { constructor() { super(); this.isNode = true; } }
class NdW extends IpW { constructor() { super(); this.isNode = true; } }
class NdWf extends IpWf { constructor() { super(); this.isNode = true; } }
class NdLet extends IpLet { constructor() { super(); this.isNode = true; } }
class NdLate extends IpLate { constructor() { super(); this.isNode = true; } }
later();
// Defined after the assignment: the binding holds the other class now.
class NdLate2 extends IpLate { constructor() { super(); this.isNode = true; } }
class NdDflt extends Dflt { constructor() { super(); this.isNode = true; } }
// The parent constructor is replaced after the definition: `super()` calls
// the new one, the prototype chain keeps the old one (10.2.1.3 step 5).
class NdRe extends IpEv { constructor() { super(); this.isNode = true; } }
Object.setPrototypeOf(NdRe, IpOther);
// A class defined on every call names the same binding each time.
const make = () => { class NdIn extends IpEv { constructor() { super(); this.isNode = true; } } return new NdIn(); };
export const run = () =>
  [NdPlain, NdRen, NdMid, NdStar, NdOther, NdShadow, NdW, NdWf, NdLet, NdLate, NdLate2, NdDflt, NdRe]
    .map((C) => show(new C()))
    .concat([show(make()), show(make())])
    .join(" ");
