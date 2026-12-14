// R-UNBORN-PROTO-MISS: Object.prototype gains a key through
// Object.defineProperty BEFORE the first miss; the miss must see it (the
// prototype is born by the write, then the read finds the key). Known gap
// while a compiled program cannot add to Object.prototype (DEC 250): perry
// throws at the defineProperty where node does not.
const o: any = { x: 1 };
Object.defineProperty(Object.prototype, "unbornDefined", { value: 7, configurable: true, enumerable: false, writable: true });
console.log(o.unbornDefined, ({} as any).unbornDefined, "unbornDefined" in o);
delete (Object.prototype as any).unbornDefined;
console.log(o.unbornDefined);
