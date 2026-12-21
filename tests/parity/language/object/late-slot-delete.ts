// DEL-KEY: delete a birth key and a late key of a laid-out literal; reads of
// the others, `in`, re-add order, spread after the delete.
const dict: any = {};
function make(id: number) { dict[id] = { h: id, v: id + 1, q: id * 3 }; }
function late(o: any) { o.table = [o.q]; o.blocks = o.h * 2; }
function drop(o: any) { delete o.q; }
function dropLate(o: any) { delete o.blocks; }
function show(o: any) {
  console.log(o.h, o.v, o.q, o.table, o.blocks, "q" in o, "blocks" in o, o.hasOwnProperty("q"),
    Object.keys(o).join(","), JSON.stringify(o), JSON.stringify({ ...o }));
}
for (let i = 0; i < 3; i++) make(i);
const os = [dict[0], dict[1], dict[2]];
for (const o of os) late(o);
show(os[0]);
drop(os[0]);
show(os[0]);
dropLate(os[1]);
show(os[1]);
os[0].q = 99;
show(os[0]);
os[1].blocks = 7;
show(os[1]);
drop(os[2]); dropLate(os[2]);
show(os[2]);
const copy = { ...os[2] };
console.log(JSON.stringify(copy), Object.keys(copy).join(","));
let s = 0;
for (let r = 0; r < 300; r++) for (const o of os) s += o.h + (o.q === undefined ? 0 : o.q) + (o.blocks === undefined ? 1 : o.blocks);
console.log(s);
