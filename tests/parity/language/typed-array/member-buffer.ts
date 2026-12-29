// What makes a Buffer and what makes a Uint8Array, and whose method a call on
// the result runs.
const kind = (v: any) => `${Buffer.isBuffer(v) ? "Buffer" : v.constructor.name} ${Object.getPrototypeOf(v) === Buffer.prototype}`;
const list = (v: any) => (ArrayBuffer.isView(v) ? kind(v) + ":" + Array.from(v as any).join() : String(v));
const show = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "throws", e.name, e.code); } };
const buf: any = Buffer.from([10, 20, 30]);
show("slice", () => { const s = buf.slice(1); s[0] = 21; return list(s) + " " + buf[1]; });
show("fill", () => list(Buffer.alloc(4).fill("ab")));
show("subarray", () => list(buf.subarray(0, 2)));
show("map", () => list(buf.map((x: number) => x + 1)));
show("map subarray", () => list(buf.map((x: number) => x + 1).subarray(0, 1)));
show("map slice shares", () => { const m = buf.map((x: number) => x); const s = m.slice(0, 1); s[0] = 99; return m[0]; });
show("map toString", () => buf.map((x: number) => x + 60).toString("hex"));
show("filter fill", () => list(buf.filter((x: number) => x > 5).fill("ab")));
show("filter subarray", () => list(buf.filter((x: number) => x > 10).subarray(1)));
show("with", () => list(buf.with(0, 1)));
show("toSorted", () => list(buf.toSorted()));
show("toReversed", () => list(buf.toReversed()));
show("toReversed slice copies", () => { const m = buf.toReversed(); const s = m.slice(0, 1); s[0] = 99; return m[0]; });
const up: any = Uint8Array.prototype;
show("borrowed map", () => list(up.map.call(buf, (x: number) => x).subarray(0, 1)));
show("borrowed filter", () => list(up.filter.call(buf, () => true).fill("ab")));
show("borrowed subarray", () => list(up.subarray.call(buf, 1).fill("ab")));
show("borrowed slice", () => list(up.slice.call(buf, 1).fill("ab")));
show("sort", () => list(buf.sort((a: number, b: number) => b - a).subarray(1)));
show("reverse", () => list(buf.reverse().fill("ab")));
// Uint8Array, not Buffer.
const enc: any = new TextEncoder().encode("hey");
show("encode", () => list(enc) + " " + list(enc.subarray(1)) + " " + list(enc.slice(1)) + " " + list(enc.fill(1)));
show("Uint8Array.from", () => { const a: any = Uint8Array.from(Buffer.from([1, 2, 3])); return list(a) + " " + list(a.subarray(1)); });
show("Uint8Array.of", () => list((Uint8Array.of(4, 5) as any).subarray(1)));
show("new over Buffer", () => { const a: any = new Uint8Array(Buffer.from([1, 2, 3])); return list(a.subarray(1)); });
show("structuredClone", () => { const a: any = structuredClone(Buffer.from([1, 2, 3])); const s = a.slice(1); s[0] = 9; return list(a) + " " + list(s) + " " + a[1]; });
show("structuredClone typed", () => list((structuredClone(new Int16Array([1, 2, 3])) as any).subarray(1)));
const c = new MessageChannel();
c.port2.on("message", (a: any) => { show("message", () => list(a) + " " + list(a.subarray(1)) + " " + list(a.slice(1))); c.port1.close(); later(); });
c.port1.postMessage(Buffer.from([1, 2, 3]));
async function later() {
  const d: any = new Uint8Array(await crypto.subtle.digest("SHA-256", new Uint8Array([1])));
  show("digest", () => list(d.subarray(0, 2)));
  const b: any = await new Response("abc").bytes();
  show("bytes", () => list(b) + " " + list(b.subarray(1)) + " " + list(b.slice(1)));
  const bb: any = await new Blob(["abc"]).bytes();
  show("blob bytes", () => list(bb) + " " + list(bb.subarray(1)));
  const r: any = await new Blob(["abc"]).stream().getReader().read();
  show("stream chunk", () => list(r.value) + " " + list(r.value.subarray(1)));
  const q: any = await new Response("abc").body!.getReader().read();
  show("body chunk", () => list(q.value) + " " + list(q.value.subarray(1)));
}
