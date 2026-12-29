// Repeated reads of the methods of the global crypto object, while a program
// replaces a method, defines an accessor over it, and removes both again.
const c: any = globalThis.crypto;
const first = c.randomUUID, values = c.getRandomValues;
const read = () => {
  const u = c.randomUUID, v = c.getRandomValues;
  return [typeof u, u === c.randomUUID, u === first, v === values, v === c.getRandomValues].join();
};
const id = () => /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(c.randomUUID());
for (let i = 0; i < 4; i++) console.log(read(), id(), c.getRandomValues(new Uint8Array(4)).length, first.name, first.length);
console.log("randomUUID" in c, Object.hasOwn(c, "randomUUID"));
c.extra = 1;
for (let i = 0; i < 2; i++) console.log(read(), c.extra, c.missing);
c.randomUUID = () => "mine";
for (let i = 0; i < 3; i++) console.log(typeof c.randomUUID, c.randomUUID(), c.getRandomValues === values);
c.randomUUID = undefined;
for (let i = 0; i < 2; i++) console.log(c.randomUUID, c.getRandomValues === values);
Object.defineProperty(c, "getRandomValues", { get() { return "accessor"; }, configurable: true });
for (let i = 0; i < 2; i++) console.log(c.getRandomValues, c.randomUUID);
console.log(delete c.randomUUID, delete c.getRandomValues, delete c.extra);
for (let i = 0; i < 2; i++) console.log(typeof c.randomUUID, id(), typeof c.getRandomValues);
let n = 0;
for (let i = 0; i < 5000; i++) { if (i % 1000 === 0) c["k" + i] = {}; n += c.randomUUID ? c.randomUUID().length : 0; }
console.log(n);
