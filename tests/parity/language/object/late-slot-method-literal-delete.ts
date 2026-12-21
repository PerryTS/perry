// R-LATE-SLOTS: a literal with function values is born on its family, so a
// late key's store and a delete of a birth key find the family's layout.
const t: any = {
  a: 1,
  b: 2,
  add() { this.q = 5; return this.q + this.a; },
  del() { delete this.a; return this.a; },
  again() { this.a = 11; return this.a + this.b; },
};
console.log("transition", t.add(), t.del(), t.again(), Object.keys(t).join(","));
function mk(n: number): any { return { a: n, b: 2, again() { return this.b; } }; }
function mk2(n: number): any { return { a: n, b: 2, again: function () { return 1; } }; }
const u = mk(process.argv.length);
delete u.a;
const v = mk2(process.argv.length);
delete v.a;
const k = "again";
console.log(typeof u[k], Object.keys(u).join(","), u.again(), typeof v[k], Object.keys(v).join(","), v.again(), v.b);
