// parity-node-argv: --expose-gc
// unregister with a token shared by many cells removes all of them; a second unregister finds none.
const reg = new FinalizationRegistry<number>((_h) => {});
const keep: object[] = [];
const shared = { shared: true };
const other = { other: true };
for (let i = 0; i < 1000; i++) {
  const o = { i: i };
  keep.push(o);
  reg.register(o, i, i % 3 === 0 ? other : shared);
}
console.log(reg.unregister(shared), reg.unregister(shared), reg.unregister(other), reg.unregister(other));
const t = { t: 1 };
reg.register(keep[0], 0, t);
console.log(reg.unregister(t), reg.unregister({}));
let err = "";
try { const o = {}; reg.register(o, o as any); } catch (e: any) { err = e.constructor.name; }
console.log("same target/held: " + err);
try { reg.unregister(1 as any); } catch (e: any) { err = e.constructor.name; }
console.log("bad token: " + err);
console.log(keep.length);
