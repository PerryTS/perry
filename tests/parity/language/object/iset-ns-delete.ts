// R-ISET: a delete through the summary may remove a member's own key.
const k: string = Object.keys(JSON.parse('{"keys":1}'))[0];
const ok: any = Object.keys;
ok.tag = function () {
  return 1;
};
const g: any = (Object as any)[k];
delete g.tag;
const t: any = ok.tag;
console.log(typeof t);
console.log(t === undefined ? "gone" : t());
console.log(Object.keys({ a: 1, b: 2 }).length);
