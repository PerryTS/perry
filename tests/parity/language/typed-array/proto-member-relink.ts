// A prototype of the chain has another prototype (restored before the output).
const a: any = new Uint8Array([3, 1, 2]);
const f: any = new Float32Array([3, 1, 2]);
const TA = Object.getPrototypeOf(Uint8Array.prototype);
const out: string[] = [a.subarray(1).join(), f.fill(1, 1).join()];
try { Object.setPrototypeOf(Uint8Array.prototype, { subarray: () => "relinked subarray" }); } catch (e: any) { out.push(e.name); }
try { out.push(String(a.subarray(1))); } catch (e: any) { out.push(e.name); }
try { a.fill(1); out.push("filled"); } catch (e: any) { out.push(e.name); }
try { out.push(String(f.subarray(1).length)); } catch (e: any) { out.push(e.name); }
Object.setPrototypeOf(Uint8Array.prototype, TA);
console.log(out.join("\n"));
