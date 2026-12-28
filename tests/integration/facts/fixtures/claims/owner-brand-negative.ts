// An indexed-owner region takes the element kind of a proven owner from the
// facts and tests no brand. The negative control `ownerkind` claims another
// kind for every owner.
const a = new Uint8Array(16);
let s = 0;
for (let i = 0; i < a.length; i++) a[i] = (i * 37) & 255;
for (let i = 0; i < a.length; i++) s = (s + a[i]) | 0;
console.log(s);
