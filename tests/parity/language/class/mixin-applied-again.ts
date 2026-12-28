// Each application of one mixin has its own private names and super.
const M = (Base: any) => class extends Base { #x = 1; getX() { return this.#x; } bump() { this.#x++; return super.getX ? super.getX() : -1; } };
class Root { r = 0; }
try { const C = M(M(M(Root))); const o: any = new C(); console.log(o.getX(), o.bump(), o.bump(), o.getX(), o.r); } catch (e: any) { console.log(String(e)); }
const N = (Base: any) => class N extends Base { static #c = 0; #x: any; constructor(...a: any[]) { super(...a); this.#x = ++N.#c; } #p() { return this.#x; } depth(): any { return [this.#p(), ...(super.depth ? super.depth() : [])]; } get acc() { return this.#x; } };
try { const C = N(N(N(Object))); const o: any = new C(); const o2: any = new C(); console.log(o.depth(), o2.depth(), o.acc); } catch (e: any) { console.log(String(e)); }
