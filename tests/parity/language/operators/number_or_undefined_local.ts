// Number-or-undefined locals: arithmetic, comparisons, keys, concat, typeof.
const res: string[] = [];
function f(line: Uint8Array, k: number) {
  var Y, Cb;
  Y = line[k];
  Cb = line[k + 1];
  const r = Y + 1.402 * (Cb - 128);
  const s = Y * 2 - Cb / 4;
  res.push(String(r), String(s), String(Y - 1), String(Y + Cb));
  res.push(String(Y < 10), String(Y === undefined), String(Y == null), String(Cb > 3));
  res.push("" + Y, `${Cb}`, typeof Y, typeof Cb);
  const o: Record<string, number> = { "undefined": 7, "3": 9 };
  res.push(String(o[Y as any]), String(o[Cb as any]));
  return Y;
}
const buf = new Uint8Array([3, 200, 5]);
f(buf, 0);
f(buf, 2);   // Cb out of bounds -> undefined
f(buf, 5);   // both undefined
// in a closure, with a loop (getData shape)
const g = (function () {
  return function (line: Uint8Array, n: number) {
    var Y, Cb, Cr, acc = 0;
    for (var x = 0; x < n; x++) {
      Y = line[x]; Cb = line[x + 1]; Cr = line[x + 2];
      acc += Y + 1.772 * (Cb - 128) - 0.714 * (Cr - 128);
    }
    return [acc, "" + Y, "" + Cr, typeof Cr, Cr === undefined];
  };
})();
res.push(String(g(buf, 1)), String(g(buf, 3)));
// a let that is assigned undefined explicitly later
function h(a: Float64Array) {
  let v = a[0];
  let t = v * 3;
  v = a[9];
  return [t, v, v * 3, v + 1, "" + v, typeof v, v !== v].join("|");
}
res.push(h(new Float64Array([2.5])));
console.log(res.join("\n"));
