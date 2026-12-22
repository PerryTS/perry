// An object argument after the first must be read where it is now, not where it
// was before an earlier argument's valueOf collected.
let sink = 0;
function churn(): void { for (let i = 0; i < 3000; i++) { const o = { a: i, b: [i, i + 1], c: "s" + i }; sink += o.b.length; } }
const n = (v: number): any => ({ pad: [v, v], valueOf() { churn(); return this.pad[1]; } });
function run(label: string, f: (a: any) => any, want: string): void {
  for (const K of [Uint8Array, Uint32Array] as any[]) {
    let bad = 0, thrown = 0, first = "";
    for (let i = 0; i < 300; i++) {
      const a = new K([0, 1, 2, 3, 4, 5, 6, 7]);
      try { const r = f(a); const s = ArrayBuffer.isView(r) ? Array.prototype.join.call(r) : String(r); if (s !== want) { bad++; if (!first) first = s; } }
      catch (e: any) { thrown++; if (!first) first = String(e); }
    }
    console.log(label + " " + K.name + ": wrong " + bad + " threw " + thrown + " of 300" + (first ? " first " + first + " want " + want : ""));
  }
}
run("copyWithin", (a) => a.copyWithin(n(0), n(4), n(6)), "4,5,2,3,4,5,6,7");
run("slice", (a) => a.slice(n(1), n(4)), "1,2,3");
run("subarray", (a) => a.subarray(n(1), n(4)), "1,2,3");
run("fill", (a) => a.fill(n(9), n(1), n(3)), "0,9,9,3,4,5,6,7");
run("with", (a) => a.with(n(1), n(9)), "0,9,2,3,4,5,6,7");
run("set", (a) => { a.set([n(8), n(9)], n(2)); return a; }, "0,1,8,9,4,5,6,7");
run("indexOf", (a) => a.indexOf(5, n(1)), "5");
