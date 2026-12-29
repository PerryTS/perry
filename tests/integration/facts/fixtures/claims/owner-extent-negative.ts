// An indexed-owner region takes the birth length of a proven owner as its
// extent. The length argument here may be a string; the negative control
// `tabirthlen` takes its Number interval (8) as the birth length, and the
// second loop would read four elements past the four that exist.
const n: any = process.argv.length > 100 ? 8 : "4";
const a = new Float64Array(n);
let s = 0;
for (let i = 0; i < 4; i++) a[i] = i + 0.5;
for (let i = 0; i < a.length; i++) s += a[i];
console.log(s);
