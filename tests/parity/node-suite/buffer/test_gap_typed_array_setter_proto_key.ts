// A key computed at run time may be "__proto__": the store then relinks the
// view, and a later named store reaches the new prototype's setter.
let calls = 0;
const key = ["__pro", "to__"].join("");
const other = ["wat", "ched"].join("");
function relink(view: any, k: string, p: any) { view[k] = p; }
function loop(view: Uint8Array, k: string) {
  let sum = 0;
  for (let i = 0; i < view.length; i++) {
    (view as any)[k] = i;
    sum += view[i];
  }
  return sum;
}
const view = new Uint8Array([1, 2, 3, 4]);
const parent = Object.create(Uint8Array.prototype, {
  watched: { set(this: any, _v: any) { calls++; if (calls === 2) this.buffer.transfer(); } },
});
try {
  relink(view, key, parent);
  console.log("relinked", Object.getPrototypeOf(view) === parent, Object.hasOwn(view, key));
} catch (e: any) { console.log("refused", e.name); }
console.log("sum", loop(view, other), calls, view.length);
