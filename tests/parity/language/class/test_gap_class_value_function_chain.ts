// A class made in a function inherits from its heritage, else from Function.prototype; its instance members are not its own.
function mk() { return class { g() { return 1; } }; }
const C: any = mk();
const t = (n: string, f: () => any) => { let r: any; try { r = f(); } catch (e: any) { r = "throw " + e.name; } console.log(n, r); };
t("call", () => typeof C.call); t("apply", () => typeof C.apply); t("bind", () => typeof C.bind);
t("same", () => C.call === Function.prototype.call && C.apply === Function.prototype.apply && C.bind === Function.prototype.bind);
const k: any = ["ca" + "ll", "app" + "ly", "bi" + "nd", "toStr" + "ing", "hasOwn" + "Property", "construc" + "tor", "valueOf", "isPrototypeOf", "zz"];
for (const n of k) t("computed " + n, () => typeof C[n] + " " + (n in C) + " " + (C[n] === (Function.prototype as any)[n]) + " " + (Reflect.get(C, n) === (Function.prototype as any)[n]));
t("toString", () => C.toString === Function.prototype.toString);
t("hop", () => C.hasOwnProperty === Object.prototype.hasOwnProperty);
t("ctor", () => C.constructor === Function);
t("inst", () => C instanceof Function);
t("proto", () => Object.getPrototypeOf(C) === Function.prototype);
t("hasInst", () => typeof C[Symbol.hasInstance]);
t("own", () => C.hasOwnProperty("call"));
{
function base() { return class { m() { return "m"; } get acc() { return 1; } f = 3; static s = 1; }; }
function der(B: any) { return class extends B { k() { return "k"; } static own = 2; }; }
class Decl { dm() { return 1; } static ds = 5; static dc() { return 6; } }
class Decl2 extends Decl { dm2() { return 1; } }
function fn(this: any) {} (fn as any).fs = 7; fn.prototype.pm = () => 1;
const row = (n: string, C: any) => { const o: any[] = []; for (const k of ["m", "acc", "f", "k", "dm", "dm2", "pm", "nothing", "then", "push", "message"]) o.push(typeof C[k]); console.log(n, o.join(), C.m, C.k, C.dm, C.constructor === Function, typeof C.call, C.own, C.s, C.ds, C.fs); };
const B: any = base(), D: any = der(B), DD: any = der(D);
row("base", B); row("der", D); row("derder", DD);
row("decl", Decl); row("der decl", der(Decl)); row("der decl2", der(Decl2)); row("derder decl", der(der(Decl2)));
row("der fn", der(fn)); row("der Object", der(Object)); row("der Array", der(Array)); row("der Error", der(Error)); row("der Map", der(Map)); row("der Promise", der(Promise));
const N: any = der(B); Object.setPrototypeOf(N, null); console.log(N.m, N.k, N.s, N.call, N.own, "k" in N);
const Q: any = der(B); Object.setPrototypeOf(Q, { m: 8 }); console.log(Q.m, Q.k, Q.s, Q.call, Q.own, Q.hasOwnProperty("own"));
const Z: any = base(); Object.setPrototypeOf(Z, null); console.log(Z.m, Z.f, Z.s, Z.call); Object.setPrototypeOf(Z, Decl); console.log(Z.m, Z.dm, Z.ds, Z.dc(), typeof Z.call);
console.log(der(Decl).dc(), typeof der(Array).from, der(Array).of(1, 2).length, typeof der(Promise).all, typeof (der(Error) as any).captureStackTrace, new DD().k(), new DD().m());
try { D.k(); console.log("called"); } catch (e: any) { console.log(e.name); }
try { B.m(); console.log("called"); } catch (e: any) { console.log(e.name); }
}
{
function own() { return class { static bind() { return "own bind"; } }; }
const O: any = own();
class S0 { static bind() { return "s"; } }
function inh(B: any) { return class extends B { }; }
const I: any = inh(O); console.log(I.bind());
const I0: any = inh(S0); console.log(I0.bind());
const f = I.bind; console.log(f());
function nul() { return class extends (null as any) { static s = 1; }; }
const N: any = nul();
console.log(typeof N.call, Object.getPrototypeOf(N) === Function.prototype, typeof N.toString, N.constructor === Function);
}
