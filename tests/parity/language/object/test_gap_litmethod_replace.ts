// LITMETHOD: the method slot rewritten (assignment, defineProperty, delete) beside a pool read.
function mkA(a: number) { return { a, m(x: number) { return x + this.a; } }; }
function mkB(a: number) { return { a, m(x: number) { return x * this.a; } }; }
function mkC(a: number) { return { a, m(x: number) { return x - this.a; } }; }
const pa: any[] = [mkA(1), mkA(2)];
const pb: any[] = [mkB(3), mkB(4)];
const pc: any[] = [mkC(5), mkC(6)];
function run(p: any[], tag: string) {
  const out: string[] = [];
  for (let i = 0; i < 3; i++) {
    const o = p[i % 2];
    try { out.push(String(o.m(10))); } catch (e: any) { out.push("TE:" + (e instanceof TypeError)); }
  }
  console.log(tag, out.join(","));
}
run(pa, "a0"); run(pb, "b0"); run(pc, "c0");
pa[0].m = function (x: number) { return 1000 + x; };
Object.defineProperty(pb[1], "m", { value: (x: number) => -x, writable: true, configurable: true, enumerable: true });
delete pc[0].m;
run(pa, "a1"); run(pb, "b1"); run(pc, "c1");
(pc[1] as any).m = 42;
run(pc, "c2");
