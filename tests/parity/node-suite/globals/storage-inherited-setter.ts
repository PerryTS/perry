// parity-node-argv: --experimental-webstorage --localstorage-file=$TMPDIR/storage_inherited_setter.sqlite
// A store on a Storage area runs no setter of Storage.prototype.
const ran: string[] = [];
const st: any = localStorage;
st.clear();
for (const k of ["p1", "p2", "p3", "p4", "p5"]) {
  Object.defineProperty(Storage.prototype, k, { set(v) { ran.push(k + "=" + v); st.clear(); }, configurable: true });
}
function put(o: any, k: string, v: any) { o[k] = v; }
const show = (label: string, k: string) => console.log(label, st.getItem(k), st.length, ran.splice(0).join());
st.setItem("p1", "a"); show("setItem", "p1");
st.setItem("p1", "b"); show("setItem again", "p1");
st.p2 = "a"; show("named", "p2");
put(st, "p3", "a"); put(st, "p3", "b"); show("keyed", "p3");
Object.defineProperty(st, "p4", { value: "a", writable: true, enumerable: true, configurable: true }); show("define", "p4");
Object.assign(st, { p5: "a" }); show("assign", "p5");
st.removeItem("p1"); show("remove", "p1");
st.clear(); show("clear", "p2");
