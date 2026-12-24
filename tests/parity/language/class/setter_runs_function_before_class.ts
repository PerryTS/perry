// A function that a setter or another call through a property runs before the
// class of its block meets the class in its dead zone.
const show = (name: string, run: () => unknown) => {
  try {
    console.log(name, run());
  } catch (e: any) {
    console.log(name, e.name + ": " + e.message);
  }
};
const obj: any = { set prop(f: () => unknown) { this.got = f(); }, get at() { return this; } };

show("setter", () => { obj.prop = make; class P { x = 1; } function make() { return new P(); } return "none"; });
show("computed", () => { obj["pr" + "op"] = make; class P { x = 1; } function make() { return new P(); } return "none"; });
show("nested", () => { obj.at.at.prop = make; class P { x = 1; } function make() { return new P(); } return "none"; });
show("through another", () => { obj.prop = first; class P { x = 1; } function first() { return second(); } function second() { return new P(); } return "none"; });
show("static read", () => { obj.prop = make; class P { static s = 1; } function make() { return P.s; } return "none"; });
show("extends", () => { obj.prop = make; class P {} function make() { return class extends P {}; } return "none"; });
show("stored then called", () => { const o: any = {}; o.make = make; o.make(); class P { x = 1; } function make() { return new P(); } return "none"; });
show("proxy", () => {
  const p: any = new Proxy({}, { set(_t, _k, f) { f(); return true; } });
  p.any = make;
  class P { x = 1; }
  function make() { return new P(); }
  return "none";
});
show("class setter", () => {
  class S { static set run(f: () => unknown) { f(); } }
  S.run = make;
  class P { x = 1; }
  function make() { return new P(); }
  return "none";
});
show("stored only", () => { const o: any = {}; o.make = make; class P { x = 1; } function make() { return new P(); } return o.make().x; });
show("after the class", () => { class P { x = 1; } obj.prop = make; function make() { return new P(); } return obj.got.x; });
show("exports", () => { const exports: any = {}; exports.make = make; class P { x = 1; } function make() { return new P(); } return exports.make().x; });
show("exports called", () => { const exports: any = {}; exports.make = make; exports.make(); class P { x = 1; } function make() { return new P(); } return "none"; });
show("exports called inside", () => { const exports: any = {}; exports.make = make; run(); class P { x = 1; } function make() { return new P(); } function run() { exports.make(); } return "none"; });
