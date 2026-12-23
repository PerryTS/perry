// R-DIFF-CLIP run condition: a write of `pos` or of the difference between
// the let and the guard; a second declarator.
const tbl = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
function r1(n: number, pos: number): string {
  let r = n - pos;
  pos += 10;
  if (r < 4) return "small";
  return pos + ":" + (pos <= 8) + ":" + String(tbl[pos]) + ":" + (pos | 0);
}
function r2(n: number, pos: number): string {
  let r = n - pos;
  r = 100;
  if (r < 4) return "small";
  return pos + ":" + (pos <= 8) + ":" + String(tbl[pos]) + ":" + (pos | 0);
}
function r3(n: number, pos: number): string {
  var r = n - pos;
  var w = pos * 2;
  var pos = w;
  if (r < 4) return "small";
  return pos + ":" + (pos <= 8) + ":" + String(tbl[pos]) + ":" + (pos | 0);
}
function r4(n: number, pos: number): string {
  // The test itself writes.
  let r = n - pos;
  if ((pos += 5, r < 4)) return "small";
  return pos + ":" + (pos <= 8) + ":" + String(tbl[pos]) + ":" + (pos | 0);
}
function r5(n: number, pos: number): string {
  // Honest: nothing between.
  const r = n - pos;
  if (r < 4) return "small";
  return pos + ":" + (pos <= 8) + ":" + String(tbl[pos]) + ":" + (pos | 0);
}
const ps = [0, 5, 8, 9, 11, 100, 70000, 4294967296];
for (let i = 0; i < ps.length; i++)
  console.log(r1(12, ps[i]), r2(12, ps[i]), r3(12, ps[i]), r4(12, ps[i]), r5(12, ps[i]));
