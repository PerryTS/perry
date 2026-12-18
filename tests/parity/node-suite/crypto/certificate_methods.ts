import { Certificate } from "node:crypto";
console.log(Object.keys(Certificate).join(","), Object.keys(Certificate.prototype).join(","));
for (const c of [new Certificate(), Certificate()]) {
  console.log(c instanceof Certificate, Object.getPrototypeOf(c) === Certificate.prototype);
  console.log(Object.keys(c).length, c.exportChallenge === Certificate.exportChallenge);
  console.log(JSON.stringify(c.exportChallenge("bad")));
}
for (const name of ["exportChallenge", "exportPublicKey", "verifySpkac"]) {
  const d = Object.getOwnPropertyDescriptor(Certificate, name)!;
  const p = Object.getOwnPropertyDescriptor(Certificate.prototype, name)!;
  console.log(name, d.value.name, d.value.length, d.writable, d.enumerable, d.configurable);
  console.log(p.value === d.value, p.writable, p.enumerable, p.configurable);
  console.log(JSON.stringify(d.value("bad")), JSON.stringify(d.value(Buffer.alloc(0))));
  try { d.value(123); } catch (e: any) { console.log(e.name, e.code, e.message); }
}
console.log(JSON.stringify(Certificate.exportChallenge("bad")));
