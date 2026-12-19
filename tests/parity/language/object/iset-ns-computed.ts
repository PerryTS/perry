// R-ISET: a computed-key store through the summary is seen by a computed and
// a named read of the member.
const k: string = Object.keys(JSON.parse('{"freeze":1}'))[0];
const k2: string = Object.keys(JSON.parse('{"mark":1}'))[0];
const g: any = (Object as any)[k];
g[k2] = function () {
  return 11;
};
const f: any = Object.freeze;
console.log(f.mark(), f[k2]());
console.log(typeof (Object.keys as any)[k2]);
