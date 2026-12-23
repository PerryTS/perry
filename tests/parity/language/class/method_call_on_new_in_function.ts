// A method with a numeric field called on `new K()` itself, inside a function.
class K { a: number = 3; m(x: number) { return 255 + this.a; } add(x: number) { return x + this.a; } }
class L extends K { a: number = 4; }
function once() { console.log(new K().m(Number("1")), new K().add(Number("1.5"))); }
function sub() { return new L().m(1) + new L().add(2); }
once();
console.log(sub());
export {};
