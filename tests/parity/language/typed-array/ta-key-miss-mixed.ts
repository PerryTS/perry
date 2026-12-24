// A property named "undefined" reaches the chain of a typed array through a value that is an own object or a
// prototype of the chain: the read under a missed key must give it.
const t = new Uint8Array([0, 5, 120, 3, 100, 0, 9, 77]);
const s = new Uint8Array([1, 0, 7, 3]);
function name(): string {
  return process.argv.length > 99 ? "x" : "undef" + "ined";
}
function f(i: number): string {
  const x = (t[s[i]] || 12) + s[0];
  const y = t[s[i]];
  const k = s[i];
  const z = t[k];
  return x + "|" + y + "|" + typeof y + "|" + z;
}
function show(label: string): void {
  console.log(label, f(0), f(1), f(4), f(9));
}
function kind_named(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Uint8Array.prototype;
  p["undefined"] = 7;
}
function shared_named(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Object.getPrototypeOf(Uint8Array.prototype);
  p["undefined"] = 7;
}
function kind_computed(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Uint8Array.prototype;
  p[name()] = 7;
}
function shared_computed(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Object.getPrototypeOf(Uint8Array.prototype);
  p[name()] = 7;
}
function kind_undefkey(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Uint8Array.prototype;
  const k: any = s[9]; p[k] = 7;
}
function shared_undefkey(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Object.getPrototypeOf(Uint8Array.prototype);
  const k: any = s[9]; p[k] = 7;
}
function kind_getter(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Uint8Array.prototype;
  Object.defineProperty(p, "undefined", { get() { return 7; }, configurable: true });
}
function shared_getter(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Object.getPrototypeOf(Uint8Array.prototype);
  Object.defineProperty(p, "undefined", { get() { return 7; }, configurable: true });
}
function kind_assign(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Uint8Array.prototype;
  Object.assign(p, { undefined: 7 });
}
function shared_assign(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Object.getPrototypeOf(Uint8Array.prototype);
  Object.assign(p, { undefined: 7 });
}
function kind_relink(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Uint8Array.prototype;
  Object.setPrototypeOf(p, { undefined: 7 });
}
function shared_relink(): void {
  const c: any = { a: process.argv.length > 99 };
  const p: any = c.a ? c : Object.getPrototypeOf(Uint8Array.prototype);
  Object.setPrototypeOf(p, { undefined: 7 });
}
show("before");
try {
  kind_named();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("kind named");
delete (Uint8Array.prototype as any).undefined;
try {
  shared_named();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("shared named");
delete (Object.getPrototypeOf(Uint8Array.prototype) as any).undefined;
try {
  kind_computed();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("kind computed");
delete (Uint8Array.prototype as any).undefined;
try {
  shared_computed();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("shared computed");
delete (Object.getPrototypeOf(Uint8Array.prototype) as any).undefined;
try {
  kind_undefkey();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("kind undefkey");
delete (Uint8Array.prototype as any).undefined;
try {
  shared_undefkey();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("shared undefkey");
delete (Object.getPrototypeOf(Uint8Array.prototype) as any).undefined;
try {
  kind_getter();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("kind getter");
delete (Uint8Array.prototype as any).undefined;
try {
  shared_getter();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("shared getter");
delete (Object.getPrototypeOf(Uint8Array.prototype) as any).undefined;
try {
  kind_assign();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("kind assign");
delete (Uint8Array.prototype as any).undefined;
try {
  shared_assign();
} catch (e) {
  console.log("threw", (e as any).message);
}
show("shared assign");
delete (Object.getPrototypeOf(Uint8Array.prototype) as any).undefined;
{
  const up: any = Object.getPrototypeOf(Object.getPrototypeOf(Uint8Array.prototype));
  shared_relink();
  const line = f(0) + " " + f(1) + " " + f(4) + " " + f(9);
  Object.setPrototypeOf(Object.getPrototypeOf(Uint8Array.prototype), up);
  console.log("shared relink", line);
}
{
  const up: any = Object.getPrototypeOf(Uint8Array.prototype);
  kind_relink();
  const line = f(0) + " " + f(1) + " " + f(4) + " " + f(9);
  Object.setPrototypeOf(Uint8Array.prototype, up);
  console.log("kind relink", line);
}
