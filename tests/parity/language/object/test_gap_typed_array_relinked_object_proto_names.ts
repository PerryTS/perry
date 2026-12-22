const t: any = new Float64Array(2);
Object.setPrototypeOf(Object.getPrototypeOf(Float64Array.prototype), { hasOwnProperty() { return { w: 9 }; } });
console.log(t.hasOwnProperty("a").w);
const u = new Float64Array(2);
console.log((u as any).hasOwnProperty("a").w, (u as any).propertyIsEnumerable === Object.prototype.propertyIsEnumerable);
