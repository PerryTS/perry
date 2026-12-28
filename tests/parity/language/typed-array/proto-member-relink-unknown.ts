// The same through a value read under a computed key.
const key = (s: string) => s.split("").reverse().join("");
const g: any = globalThis;
const a: any = new Uint8Array([3, 1, 2]);
const out: string[] = [a.subarray(1).join()];
const p: any = g[key("yarrA8tniU")].prototype;
const old = Object.getPrototypeOf(p);
try { Object.setPrototypeOf(p, { subarray: () => "relinked subarray" }); } catch (e: any) { out.push(e.name); }
try { out.push(String(a.subarray(1))); } catch (e: any) { out.push(e.name); }
Object.setPrototypeOf(p, old);
console.log(out.join("\n"));
