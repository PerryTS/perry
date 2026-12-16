// #10777: a read bound to a `const` and accumulated in a loop, beside the
// same read multiplied by one. The second line reads past the end of an
// empty Float64Array: the bound value is undefined and the sum must be NaN.
// #10777:讀取值綁到 const 後於迴圈累加,與「乘以 1」並列;第二行越界讀取,
// 綁定值為 undefined,總和必須是 NaN。
const O = { a: 1 };
function bound(n: number) { const v = O.a; let h = 0; for (let k = 0; k < n; k++) h += v; return h; }
function times(n: number) { const v = O.a * 1; let h = 0; for (let k = 0; k < n; k++) h += v; return h; }
function boundTa(a: Float64Array, n: number) { const v = a[0]; let h = 0; for (let k = 0; k < n; k++) h += v; return h; }
function timesTa(a: Float64Array, n: number) { const v = a[0] * 1; let h = 0; for (let k = 0; k < n; k++) h += v; return h; }
const fa = new Float64Array(1);
fa[0] = 2.5;
console.log(bound(5), times(5), boundTa(fa, 5), timesTa(fa, 5));
console.log(boundTa(new Float64Array(0), 2), timesTa(new Float64Array(0), 2));
