// A stream hands its reader the object it was given: the reader changes the
// prototype of what it gets after the plain-object test ran on the object.
import { Readable } from 'node:stream';
class Cell { witness = 1; }
class C { a = 1; k: any = () => "plain"; }
const o: any = { a: 0, k: () => new Cell() };
function pick(v: any): any { if (Object.getPrototypeOf(v) === Object.prototype) return v; return o; }
function show(q: any) { const r = q.k("abc"); return typeof r === "string" ? r : "cell" + r.witness; }
const n = process.argv.length + 1;
const x: any = new C();
for (let i = 0; i < n; i++) console.log(i, show(pick(x)));
const rd: any = new Readable({ objectMode: true, read() {} });
rd.on('data', (d: any) => { Object.setPrototypeOf(d, Object.prototype); });
rd.on('end', () => { for (let i = 0; i < n; i++) console.log("end", i, show(pick(x))); });
rd.push(x); rd.push(null);
