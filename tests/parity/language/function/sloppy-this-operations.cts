// Operations on `this` of a sloppy function that runs on an object and with no
// receiver, where it is the global object (ECMA-262 10.2.1.2 step 6).
function up(this: any) { this.c++; return String(this.c); }
console.log(up.call({ c: 1 }), up.call(undefined), up.call({ c: 5 }));
function del(this: any) { const r = delete this.d; return r + ":" + String(this.d); }
console.log(del.call({ d: 1, w: 2 }), del.call(undefined));
function has(this: any) { return "e" in this; }
console.log(has.call({ e: 1 }), has.call(undefined));
function rest(this: any) { const { ...r } = this; return "f" in r; }
console.log(rest.call({ f: 1 }), rest.call(undefined));
