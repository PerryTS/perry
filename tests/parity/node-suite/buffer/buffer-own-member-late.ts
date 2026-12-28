// Known difference: a call on a Buffer whose own argument gives the Buffer an own
// member of that name. The method is read before the arguments run (ECMA-262
// 13.3.6.1), so the call still runs the inherited function.
const b: any = Buffer.from([3, 1, 2]);
const v = b.fill((b.fill = () => "late", 1), 1);
console.log(ArrayBuffer.isView(v) ? "view " + Array.from(v as any).join() : typeof v + " " + String(v));
