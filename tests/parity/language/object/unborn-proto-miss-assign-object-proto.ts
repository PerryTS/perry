// R-UNBORN-PROTO-MISS: Object.prototype gains a key by plain assignment
// BEFORE the first miss; the miss must see it. Known gap while a compiled
// program cannot add to Object.prototype (DEC 250): perry throws at the
// assignment where node does not.
const o: any = { x: 1 };
(Object.prototype as any).unbornAssigned = "a";
console.log(o.unbornAssigned, ({} as any).unbornAssigned, "unbornAssigned" in o);
delete (Object.prototype as any).unbornAssigned;
console.log(o.unbornAssigned);
