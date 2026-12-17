// A captured binding that also receives a non-Number somewhere keeps its
// generic path: ToNumeric on ++, string concatenation, BigInt steps.
function strWrite(flag: boolean) {
  let c: any = 1;
  const inc = () => c++;
  const set = () => { c = "4"; };
  inc();
  if (flag) set();
  const before = c;
  const r = inc();
  return [typeof before, before, typeof r, r, typeof c, c].join(" ");
}
console.log(strWrite(false));
console.log(strWrite(true));

function bigWrite() {
  let b: any = 0;
  const step = () => { b++; return b; };
  step();
  b = 10n;
  step();
  return typeof b + " " + String(b);
}
console.log(bigWrite());

function undefWrite(k: number) {
  let u: any = 3;
  const bump = () => { u++; return u; };
  const clear = () => { u = undefined; };
  if (k > 1) clear();
  return String(bump());
}
console.log(undefWrite(1), undefWrite(2));

function nullBoolWrite() {
  let x: any = 0;
  const f = () => ++x;
  const vals: any[] = [];
  vals.push(f());
  x = null; vals.push(f());
  x = true; vals.push(f());
  x = { valueOf() { return 41; } }; vals.push(f());
  return vals.join(",");
}
console.log(nullBoolWrite());

function objCell() {
  let o: any = 5;
  const g = () => { o = [o]; };
  const h = () => o + 1;
  g();
  return h();
}
console.log(objCell());
