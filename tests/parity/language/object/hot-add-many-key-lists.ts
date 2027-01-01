// One key-add site fed receivers of four key lists, so it holds four memos:
// the primary and three ways, with different successor shapes and slots.
function addZ(o: any, v: number) { o.z = v; }
const root: any = {};
function mk(i: number): any {
  const o: any = Object.create(root);
  const k = i % 4;
  if (k === 1) o.a = i;
  if (k === 2) o.b = i;
  if (k === 3) o.c = i;
  return o;
}
const objs: any[] = [];
for (let i = 0; i < 4000; i++) { const o = mk(i); addZ(o, i * 2); objs.push(o); }
let s = 0;
for (let i = 0; i < 4000; i++) s += objs[i].z * (i % 4 + 1);
const shapes = [objs[3996], objs[3997], objs[3998], objs[3999]].map((o) => Object.keys(o).join("") + "=" + Object.values(o).join(",")).join(" ");
// An inherited setter for the key appears: every memo, way or primary, must refuse.
const log: number[] = [];
Object.defineProperty(root, "z", { set(v: number) { log.push(v); }, configurable: true });
for (let i = 0; i < 4; i++) addZ(mk(i), 100 + i);
delete root.z;
console.log(s, shapes, log.join(","));
