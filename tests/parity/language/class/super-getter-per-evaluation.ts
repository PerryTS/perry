// A getter with super reads the parent of its own class evaluation.
function mk(k: string) { class A { get g() { return 'g' + k; } m() { return 'm' + k; } } return A; }
const make = (B: any, k: string) => class extends B { get g() { return super.g + '/' + k; } };
const make2 = (B: any, k: string) => class extends B { get h() { return super.g; } };
const A = mk('1'), B = mk('2');
const D: any = make(A, 'd'), E: any = make(B, 'e');
const d = new D(), e = new E();
const D2: any = make2(A, 'd'), E2: any = make2(B, 'e');
console.log(new A().g, new B().g, d.g, e.g, new D2().h, new E2().h, Reflect.get(B.prototype, 'g', e));
