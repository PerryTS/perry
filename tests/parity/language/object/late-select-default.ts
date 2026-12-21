// R-WORD-UNSTABLE: the late-key literal is the last class of the read's
// receiver set, the selector's default arm as written; in order and out of
// order fills, and the other two literals told by their class ids.
function site(o: any) { return o.k; }
function store(o: any, v: number) { o.k = v; }
const one: any = { k: 1 };
const three: any = { a: 0, b: 0, k: 3 };
function make(): any { return { a: 0, k: 2 }; }
function addM(o: any) { o.m = "m"; }
function addN(o: any) { o.n = "n"; }
const inOrder = make(), outOfOrder = make(), bare = make();
addM(inOrder); addN(inOrder);
addN(outOfOrder); addM(outOfOrder);
let t = 0;
for (let i = 0; i < 50; i++) {
  t += site(one) * 1000 + site(three) * 100 + site(inOrder) * 10 + site(outOfOrder) + site(bare);
  store(inOrder, site(inOrder) + 1);
  store(outOfOrder, site(outOfOrder) + 2);
  store(one, 1);
}
console.log(t, site(one), site(three), site(inOrder), site(outOfOrder), site(bare));
console.log(Object.keys(inOrder).join(","), Object.keys(outOfOrder).join(","), Object.keys(bare).join(","));
console.log(JSON.stringify([one, three, inOrder, outOfOrder, bare]));
