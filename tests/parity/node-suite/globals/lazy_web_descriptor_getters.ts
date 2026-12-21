const G: any = globalThis as any;
function kind(d: any): string { return (d.get ? d.get.name : ""); }
function dump(name: string) {
  const P = G[name].prototype;
  let result = "";
  for (const k of Reflect.ownKeys(P)) result += kind(Object.getOwnPropertyDescriptor(P, k)!);
  console.log(result);
}
for (const n of ["Blob"]) dump(n);
