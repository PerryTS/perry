// A typed-array read under the key `undefined` goes up the prototype chain: the kind's prototype, the shared
// %TypedArray%.prototype. A property named "undefined" on either is what the read gives, installed after a read
// that already missed, as data or as an accessor, by name, through an alias or through Reflect.

function pick(): any {
  return process.argv.length > 99 ? {} : Int8Array.prototype;
}
function name(): string {
  return process.argv.length > 99 ? "x" : "undef" + "ined";
}
const tInt16 = new Int16Array([0, 5, 120, 3, 100, 0, 9, 77]);
const sInt16 = new Uint8Array([1, 0, 7, 3]);
function fInt16(i: number): string {
  const x = (tInt16[sInt16[i]] || 12) + sInt16[0];
  const y = tInt16[sInt16[i]];
  const k = sInt16[i];
  const z = tInt16[k];
  const w = (tInt16[sInt16[i]] + sInt16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function installInt16_0(): void {
  (Int16Array.prototype as any).undefined = 7;
}
function installInt16_1(): void {
  (Int16Array.prototype as any).undefined = "s";
}
function installInt16_2(): void {
  delete (Int16Array.prototype as any).undefined;
}
const tUint16 = new Uint16Array([0, 5, 120, 3, 100, 0, 9, 77]);
const sUint16 = new Uint8Array([1, 0, 7, 3]);
function fUint16(i: number): string {
  const x = (tUint16[sUint16[i]] || 12) + sUint16[0];
  const y = tUint16[sUint16[i]];
  const k = sUint16[i];
  const z = tUint16[k];
  const w = (tUint16[sUint16[i]] + sUint16[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function installUint16_0(): void {
  Object.defineProperty(Uint16Array.prototype, "undefined", { get() { console.log("getter runs"); return 5; }, configurable: true });
}
function installUint16_1(): void {
  delete (Uint16Array.prototype as any).undefined;
}
const tInt32 = new Int32Array([0, 5, 120, 3, 100, 0, 9, 77]);
const sInt32 = new Uint8Array([1, 0, 7, 3]);
function fInt32(i: number): string {
  const x = (tInt32[sInt32[i]] || 12) + sInt32[0];
  const y = tInt32[sInt32[i]];
  const k = sInt32[i];
  const z = tInt32[k];
  const w = (tInt32[sInt32[i]] + sInt32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function installInt32_0(): void {
  Object.setPrototypeOf(Int32Array.prototype, { undefined: 7 });
}
const tUint32 = new Uint32Array([0, 5, 120, 3, 100, 0, 9, 77]);
const sUint32 = new Uint8Array([1, 0, 7, 3]);
function fUint32(i: number): string {
  const x = (tUint32[sUint32[i]] || 12) + sUint32[0];
  const y = tUint32[sUint32[i]];
  const k = sUint32[i];
  const z = tUint32[k];
  const w = (tUint32[sUint32[i]] + sUint32[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function installUint32_0(): void {
  Object.setPrototypeOf(Uint32Array.prototype, new Proxy({}, { get: (_o, k) => (k === "undefined" ? 9 : undefined) }));
}
const tInt8 = new Int8Array([0, 5, 120, 3, 100, 0, 9, 77]);
const sInt8 = new Uint8Array([1, 0, 7, 3]);
function fInt8(i: number): string {
  const x = (tInt8[sInt8[i]] || 12) + sInt8[0];
  const y = tInt8[sInt8[i]];
  const k = sInt8[i];
  const z = tInt8[k];
  const w = (tInt8[sInt8[i]] + sInt8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function installInt8_0(): void {
  const o: any = pick(); o[name()] = 7;
}
const tUint8Clamped = new Uint8ClampedArray([0, 5, 120, 3, 100, 0, 9, 77]);
const sUint8Clamped = new Uint8Array([1, 0, 7, 3]);
function fUint8Clamped(i: number): string {
  const x = (tUint8Clamped[sUint8Clamped[i]] || 12) + sUint8Clamped[0];
  const y = tUint8Clamped[sUint8Clamped[i]];
  const k = sUint8Clamped[i];
  const z = tUint8Clamped[k];
  const w = (tUint8Clamped[sUint8Clamped[i]] + sUint8Clamped[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function installUint8Clamped_0(): void {
  Reflect.set(Uint8ClampedArray.prototype, "undefined", 7);
}
function installUint8Clamped_1(): void {
  Reflect.defineProperty(Uint8ClampedArray.prototype, "undefined", { get() { return 6; }, configurable: true });
}
function installUint8Clamped_2(): void {
  delete (Uint8ClampedArray.prototype as any).undefined;
}
const tUint8 = new Uint8Array([0, 5, 120, 3, 100, 0, 9, 77]);
const sUint8 = new Uint8Array([1, 0, 7, 3]);
function fUint8(i: number): string {
  const x = (tUint8[sUint8[i]] || 12) + sUint8[0];
  const y = tUint8[sUint8[i]];
  const k = sUint8[i];
  const z = tUint8[k];
  const w = (tUint8[sUint8[i]] + sUint8[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function installUint8_0(): void {
  (Object.getPrototypeOf(Uint8Array.prototype) as any).undefined = 8;
}
function installUint8_1(): void {
  delete Object.getPrototypeOf(Uint8Array.prototype).undefined;
}
function installUint8_2(): void {
  Object.defineProperty(Object.getPrototypeOf(Uint8Array.prototype), "undefined", { get() { return 3; }, configurable: true });
}
function installUint8_3(): void {
  delete Object.getPrototypeOf(Uint8Array.prototype).undefined;
}
function show(label: string): void {
  console.log(label, "Int16", fInt16(0), fInt16(1), fInt16(4), fInt16(9));
  console.log(label, "Uint16", fUint16(0), fUint16(1), fUint16(4), fUint16(9));
  console.log(label, "Int32", fInt32(0), fInt32(1), fInt32(4), fInt32(9));
  console.log(label, "Uint32", fUint32(0), fUint32(1), fUint32(4), fUint32(9));
  console.log(label, "Int8", fInt8(0), fInt8(1), fInt8(4), fInt8(9));
  console.log(label, "Uint8Clamped", fUint8Clamped(0), fUint8Clamped(1), fUint8Clamped(4), fUint8Clamped(9));
  console.log(label, "Uint8", fUint8(0), fUint8(1), fUint8(4), fUint8(9));
}
show("before");
installInt16_0();
show("data on the kind prototype 0");
installInt16_1();
show("data on the kind prototype 1");
installInt16_2();
show("data on the kind prototype 2");
installUint16_0();
show("getter on the kind prototype 0");
installUint16_1();
show("getter on the kind prototype 1");
installInt32_0();
show("kind prototype relinked 0");
installUint32_0();
show("kind prototype relinked to a Proxy 0");
installInt8_0();
show("alias and unknown key 0");
installUint8Clamped_0();
show("Reflect 0");
installUint8Clamped_1();
show("Reflect 1");
installUint8Clamped_2();
show("Reflect 2");
installUint8_0();
show("shared prototype 0");
installUint8_1();
show("shared prototype 1");
installUint8_2();
show("shared prototype 2");
installUint8_3();
show("shared prototype 3");
