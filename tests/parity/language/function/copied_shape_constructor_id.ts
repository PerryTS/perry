// The inliner copies `mk` here with the shape class of its `{}`. The copy of
// that constructor once kept its function id of the other module, 1, which is
// `arm` here: the program facts then read the constructor in place of `arm`
// and held that `st.n` is always a number.
import { mk } from "./fixtures/copied_shape.ts";
console.log(JSON.stringify(mk(7)));
const st = { n: 1, m: 2 };
const arm = (v: any) => { st.n = v; };
arm("str"); console.log(st.n + 1, typeof st.n);
arm({ valueOf() { return 20; } }); console.log(st.n * 2, st.n > 5);
arm(null); console.log(st.n === null, (st.n as any) ?? "nullish");
arm([1, 2]); console.log(st.n.length, String(st.n));
arm(true); console.log(st.n, typeof st.n, st.n ? "t" : "f");
arm(undefined); console.log(st.n + 1, st.n === undefined);
arm(5n); console.log(String(st.n), typeof st.n);
