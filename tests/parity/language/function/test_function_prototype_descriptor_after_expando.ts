// A function owns `prototype` from birth. An own key added first (`fn.extra = 1`)
// must not hide it from getOwnPropertyDescriptor(s) before anything reads it.
const show = (d: any) => (d ? [typeof d.value, d.writable, d.enumerable, d.configurable].join(",") : "absent");
function plain(cb: any) {}
(plain as any).extra = 1;
console.log("plain", show(Object.getOwnPropertyDescriptor(plain, "prototype")), Object.getOwnPropertyDescriptor(plain, "prototype")!.value === plain.prototype);
function listed(a: any, b: any) {}
(listed as any).extra = 2;
const ds: any = Object.getOwnPropertyDescriptors(listed);
console.log("listed", JSON.stringify(Object.keys(ds)), ds.prototype.value === listed.prototype, ds.prototype.value.constructor === listed);
function copied() {}
Object.defineProperties(copied, ds);
console.log("copied", copied.prototype === listed.prototype, (copied as any).extra, copied.length, copied.name);
function fresh() {}
console.log("fresh", show(Object.getOwnPropertyDescriptor(fresh, "prototype")));
function* gen() {}
(gen as any).extra = 3;
console.log("generator", show(Object.getOwnPropertyDescriptor(gen, "prototype")), Object.getPrototypeOf(gen.prototype) === Object.getPrototypeOf(gen).prototype);
const arrow: any = () => 1;
arrow.extra = 4;
console.log("arrow", show(Object.getOwnPropertyDescriptor(arrow, "prototype")));
async function af() {}
(af as any).extra = 5;
console.log("async", show(Object.getOwnPropertyDescriptor(af, "prototype")));
class K {}
(K as any).extra = 6;
console.log("class", show(Object.getOwnPropertyDescriptor(K, "prototype")), Object.getOwnPropertyDescriptor(K, "prototype")!.value === K.prototype);
function replaced() {}
(replaced as any).extra = 7;
replaced.prototype = { tag: 1 } as any;
console.log("replaced", (Object.getOwnPropertyDescriptor(replaced, "prototype")!.value as any).tag);
