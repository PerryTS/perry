// A write that names a method on a prototype of the chain: the call runs it.
const show = (n: string, f: () => any) => {
  try { const v = f(); console.log(n, ArrayBuffer.isView(v) ? Array.from(v as any).join() : String(v)); }
  catch (e: any) { console.log(n, "throws", e.name); }
};
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const a: any = new Uint8Array([3, 1, 2]);
const i: any = new Int32Array([3, 1, 2]);
const run = (when: string) => {
  show(when + " subarray", () => a.subarray(1));
  show(when + " fill", () => a.fill(4, 2));
  show(when + " copyWithin", () => a.copyWithin(0, 1));
  show(when + " sort", () => a.sort());
  show(when + " set", () => a.set([1]));
  show(when + " set Int32Array", () => i.set([1]));
  show(when + " slice", () => a.slice(1));
  show(when + " reverse", () => a.reverse());
  show(when + " at", () => a.at(0));
};
run("before");
const replaced = (k: string) => { try { return k + " " + TA[k].call(a, 1); } catch (e: any) { return k + " throws " + e.name; } };
try { TA.subarray = () => "new subarray"; } catch (e: any) { console.log(e.name); }
try { Object.defineProperty(TA, "fill", { value: () => "new fill" }); } catch (e: any) { console.log(e.name); }
try { delete TA.copyWithin; } catch (e: any) { console.log(e.name); }
try { Object.defineProperty(TA, "sort", { get() { return () => "new sort"; } }); } catch (e: any) { console.log(e.name); }
try { (Uint8Array.prototype as any).set = () => "kind set"; } catch (e: any) { console.log(e.name); }
const alias = [TA][0];
try { alias.slice = () => "new slice"; } catch (e: any) { console.log(e.name); }
try { Object.assign(TA, { reverse: () => "new reverse" }); } catch (e: any) { console.log(e.name); }
try { TA.__defineGetter__("at", () => () => "new at"); } catch (e: any) { console.log(e.name); }
run("after");
console.log(replaced("subarray"));
