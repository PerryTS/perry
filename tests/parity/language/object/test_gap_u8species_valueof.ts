// The operands run program code before TypedArraySpeciesCreate: a valueOf that
// gives the cell an own `constructor` or a new [[Prototype]] must be seen.
class Sub extends Uint8Array {}
function show(label: string, r: any): void { console.log(label, r.constructor.name, r.length, r[0]); }
function fresh(): any { const a = new Uint8Array([1, 2, 3, 4, 5, 6]); a.buffer; return a; }
let a: any = fresh();
show("slice ctor", a.slice({ valueOf() { a.constructor = Sub; return 1; } }, 4));
a = fresh();
show("slice proto", a.slice(1, { valueOf() { Object.setPrototypeOf(a, Sub.prototype); return 4; } }));
a = fresh();
show("slice plain", a.slice({ valueOf() { return 2; } }, 5));
a = fresh(); a.constructor = Sub;
show("slice ownctor", a.slice(1, 3));
a = fresh();
show("slice str", a.slice("1", "3"));
show("slice nobag", new Uint8Array([9, 8, 7]).slice(1));
a = fresh();
show("subarray ctor", a.subarray({ valueOf() { a.constructor = Sub; return 1; } }, 4));
a = fresh();
show("subarray proto", a.subarray(1, { valueOf() { Object.setPrototypeOf(a, Sub.prototype); return 4; } }));
a = fresh();
show("subarray plain", a.subarray({ valueOf() { return 2; } }, 5));
a = fresh(); a.constructor = Sub;
show("subarray ownctor", a.subarray(1, 3));
a = fresh();
show("subarray str", a.subarray("1", "3"));
show("subarray nobag", new Uint8Array([9, 8, 7]).subarray(1));
