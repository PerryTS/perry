// R-ISET: a computed read of a namespace's static functions under a key with
// no finite name set is one summary value; a store through it is seen by a
// named read of each member it may be, and by no other function.
const k: string = Object.keys(JSON.parse('{"assign":1}'))[0];
const g: any = (Object as any)[k];
g.tag = function () {
  return 7;
};
const a: any = Object.assign;
console.log(typeof a.tag, a.tag());
const e: any = Object.entries;
console.log(typeof e.tag);
const s: any = String.fromCharCode;
console.log(typeof s.tag);
console.log(Math.max(1, 2));
