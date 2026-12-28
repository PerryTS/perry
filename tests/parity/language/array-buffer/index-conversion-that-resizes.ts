function t(n: string, f: () => any) { let r: any; try { r = f(); } catch (e: any) { r = "throws " + e.name + ": " + e.message; } console.log(n, r); }
const AB: any = ArrayBuffer, H = (b: any) => Buffer.from(b).toString("hex");
const mk = () => { const b = new AB(8, { maxByteLength: 16 }); new Uint8Array(b).set([1, 2, 3, 4, 5, 6, 7, 8]); return b; };
t("slice end shrink", () => { const b = mk(); const r = b.slice(0, { valueOf() { b.resize(4); return 8; } }); return r.byteLength + H(r); });
t("slice start shrink", () => { const b = mk(); const r = b.slice({ valueOf() { b.resize(4); return 2; } }); return r.byteLength + H(r); });
t("slice shrink past", () => { const b = mk(); const r = b.slice(6, { valueOf() { b.resize(4); return 8; } }); return r.byteLength + H(r); });
t("slice shrink 0", () => { const b = mk(); const r = b.slice(0, { valueOf() { b.resize(0); return 8; } }); return r.byteLength + H(r); });
t("slice grow", () => { const b = mk(); const r = b.slice(0, { valueOf() { b.resize(16); return 12; } }); return r.byteLength + H(r); });
t("slice detach", () => { const b = mk(); const r = b.slice(0, { valueOf() { structuredClone(b, { transfer: [b] }); return 8; } }); return r.byteLength; });
class T extends Uint8Array { static get [Symbol.species]() { return (T as any).sp || Uint8Array; } }
t("sub after 0", () => { const b = mk(); const u = new Uint8Array(b); b.resize(0); const s = u.subarray(0, 4); return s.length + "," + s.byteOffset + "," + s.byteLength; });
t("sub after 0 b", () => { const b = mk(); const u = new Uint8Array(b); b.resize(0); const s = u.subarray(1); return s.length + "," + s.byteOffset; });
t("sub fixed 0", () => { const b = mk(); const u = new Uint8Array(b, 2, 4); b.resize(0); try { return u.subarray(0).length; } catch (e: any) { return e.constructor.name; } });
t("sub track 0", () => { const b = mk(); const u = new Uint8Array(b); b.resize(0); const s = u.subarray(); b.resize(6); return s.length + "," + u.length; });
t("sub track off", () => { const b = mk(); const u = new Uint8Array(b, 2); b.resize(1); try { return u.subarray(0).length; } catch (e: any) { return e.constructor.name; } });
t("sub conv 0", () => { const b = mk(); const u = new Uint8Array(b); const s = u.subarray(0, { valueOf() { b.resize(0); return 4; } } as any); return s.length + "," + s.byteOffset; });
t("sub conv 0b", () => { const b = mk(); const u = new Uint8Array(b); const s = u.subarray({ valueOf() { b.resize(0); return 0; } } as any); b.resize(3); return s.length + "," + s.byteOffset; });
t("sub 32", () => { const b = mk(); const u = new Uint32Array(b); b.resize(0); const s = u.subarray(0, 1); return s.length + "," + s.byteOffset; });
