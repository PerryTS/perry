// R-LATE-SLOTS: a computed store and an unknown-key store beside the named
// late stores.
const dict: any = {};
function make(id: number) { dict[id] = { h: id }; }
function named(o: any) { o.blocks = 1; o.pred = 2; }
function computed(o: any) { o["bl" + "ocks"] = 10; }
function unknown(o: any, k: string, v: any) { o[k] = v; }
make(1); make(2); make(3);
const a = dict[1], b = dict[2], c = dict[3];
computed(a);
console.log(a.blocks, a.pred, Object.keys(a).join(","), JSON.stringify(a));
named(a);
console.log(a.blocks, a.pred, Object.keys(a).join(","), JSON.stringify(a));
unknown(b, "pred", "x");
unknown(b, "zz", 5);
named(b);
console.log(b.blocks, b.pred, b.zz, Object.keys(b).join(","), JSON.stringify(b));
unknown(c, process.argv.length > 99 ? "h" : "blocks", "u");
console.log(c.blocks, c.pred, Object.keys(c).join(","), JSON.stringify(c));
let s = 0;
for (let r = 0; r < 200; r++) s += a.blocks + b.blocks + (c.pred === undefined ? 1 : 0);
console.log(s);
