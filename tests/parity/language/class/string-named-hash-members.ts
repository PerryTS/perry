// A public method, field or property may have a name that begins with `#`.
// It is an ordinary property key, and a read by that string finds it.
class Quoted { "#m"() { return "quoted"; } static t(o: any) { return o["#m"]; } static c(o: any) { return o["#m"](); } }
class Bracket { ["#m"]() { return "bracket"; } static t(o: any) { return o["#m"]; } static c(o: any) { return o["#m"](); } }
const run = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
console.log(run(() => typeof Quoted.t(new Quoted())), run(() => Quoted.c(new Quoted())));
console.log(run(() => typeof Bracket.t(new Bracket())), run(() => Bracket.c(new Bracket())));
const lit: any = { "#m": 1 }; console.log(lit["#m"]);
class Fld { "#m" = 3; static t(o: any) { return o["#m"]; } } console.log(Fld.t(new Fld()));
