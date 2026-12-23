// A getter, then a data redefinition, then a delete of the global key.
const IntrinsicMap = Map;
class ViaGetter { marker = 1; }
class ViaData { marker = 2; }
Object.defineProperty(globalThis, "Map", { get: () => ViaGetter, configurable: true, enumerable: true });
const first: any = new Map();
const firstProto: any = Map.prototype;
console.log(first.marker, firstProto === ViaGetter.prototype);
Object.defineProperty(globalThis, "Map", { value: ViaData, writable: true, configurable: true, enumerable: false });
const second: any = new Map();
const secondProto: any = Map.prototype;
console.log(second.marker, secondProto === ViaData.prototype);
console.log(delete (globalThis as any).Map);
console.log(typeof Map, "Map" in globalThis);
try {
  const third: any = new Map();
  console.log("constructed", typeof third);
} catch (e: any) {
  console.log(e instanceof ReferenceError, e.name);
}
console.log(new IntrinsicMap([[1, 2]]).size);
