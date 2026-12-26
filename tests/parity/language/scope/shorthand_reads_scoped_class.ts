// A shorthand property reads the binding its name resolves to, a class of the same scope included.
function make() {
  class A { m() { return 'inner'; } static s = 3; }
  const g = () => A;
  const o = { A, B: A, k: () => ({ A }) };
  return { ...o, g, t: typeof A, n: A.name, i: new A() instanceof A };
}
const { A, g, t, n, i, k } = make() as any;
console.log(new A().m(), g() === A, t, n, i, k().A === A, A.s);
function mk2() { class Q { v = 1 } return [Q, { Q }]; }
let Q: any = 7;
console.log(typeof mk2()[0], typeof (mk2()[1] as any).Q, Q);
function mk3() { function F() { return 'inF'; } return { F }; }
const { F } = mk3();
console.log(F());
const { Z } = (() => { class Z { static z = 'z'; } return { Z }; })();
console.log(Z.z);
const { Y } = (() => { { class Y { static z = 'y'; } return { Y }; } })();
console.log(Y.z);
function failure() { class cause { static t = "local"; } return new Error("m", { cause }); }
console.log((failure().cause as any).t);
