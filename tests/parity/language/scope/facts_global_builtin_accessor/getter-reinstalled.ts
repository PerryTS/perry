// The getter is replaced through a helper: each install is the binding from then on.
const IntrinsicMap = Map;
function installMapGetter(getter: () => any): void {
  Object.defineProperty(globalThis, "Map", { get: getter, configurable: true, enumerable: true });
}
let reads = 0;
installMapGetter(() => { reads++; return IntrinsicMap; });
const a = new Map([[1, 2]]);
class AlternateMap { marker = 7; }
installMapGetter(() => { reads++; return AlternateMap; });
const alternate: any = new Map();
console.log(alternate.marker, reads, a.size);
