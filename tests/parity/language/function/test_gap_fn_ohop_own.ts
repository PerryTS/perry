// An own hasOwnProperty on one function value of the site: store, defineProperty, assign, computed store.
function a1() {}
function a2() {}
const b1 = () => 1;
function* g1() {}
async function c1() {}
class K1 {}
class K2 {}
const bnd = a2.bind(null);
(a1 as any).hasOwnProperty = function (k: string) { return "own-store:" + k; };
Object.defineProperty(b1, "hasOwnProperty", { value: (k: string) => "own-define:" + k });
Object.assign(g1, { hasOwnProperty: (k: string) => "own-assign:" + k });
const name = ["has", "Own", "Property"].join("");
(c1 as any)[name] = (k: string) => "own-computed:" + k;
(K1 as any).hasOwnProperty = (k: string) => "own-class:" + k;
(bnd as any).hasOwnProperty = (k: string) => "own-bound:" + k;
(Math.max as any).hasOwnProperty = (k: string) => "own-builtin:" + k;
const fs: any[] = [a1, a2, b1, g1, c1, K1, K2, bnd, Math.max, Math.min];
for (const f of fs) console.log(String(f.hasOwnProperty("prototype")));
// A [[Prototype]] relinked to an object holding the key.
function r1() {}
function r2() {}
Object.setPrototypeOf(r1, { hasOwnProperty: (k: string) => "relinked:" + k });
for (const f of [r1, r2] as any[]) console.log(String(f.hasOwnProperty("name")));
