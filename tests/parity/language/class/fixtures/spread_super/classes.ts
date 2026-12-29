export class T1 extends Set<any> { constructor(...a: any[]) { super(...a); } }
export class T2 extends Set<any> { constructor(a: any) { super(a); } }
export class T3 extends Set<any> { }
export class M1 extends Map<any, any> { constructor(...a: any[]) { super(...a); } }
export class M2 extends Map<any, any> { constructor(a: any) { super(a); } }
export class M3 extends Map<any, any> { }
export class A1 extends Array<any> { constructor(...a: any[]) { super(...a); } }
export class E1 extends Error { constructor(...a: any[]) { super(...a); } }
export class P1 extends Promise<any> { constructor(f: any) { super(f); } }
export class U1 extends Uint8Array { constructor(...a: any[]) { super(...(a as [any])); } }
export class W1 extends WeakMap<any, any> { constructor(...a: any[]) { super(...a); } }
export class S1 extends URLSearchParams { constructor(...a: any[]) { super(...a); } }
export class X1 extends DOMException { constructor(...a: any[]) { super(...a); } }
export class Q { h: any; n: any; constructor(k: number) { this.n = new.target!.name; switch (k) { case 0: this.h = new T1([1]); break; case 1: this.h = new T2([1]); break; case 2: this.h = new T3([1]); break; case 3: this.h = new M1([[1, 2]]); break; case 4: this.h = new M2([[1, 2]]); break; case 5: this.h = new M3([[1, 2]]); break; case 6: this.h = new A1(1, 2); break; case 7: this.h = new E1("m"); break; case 8: this.h = new P1((r: any) => r(1)); break; case 9: this.h = new U1([1, 2]); break; case 10: this.h = new W1([]); break; case 11: this.h = new S1("a=1"); break; case 12: this.h = new X1("m", "n"); break; } } }
