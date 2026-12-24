// parity-env: PERRY_FACTS_DCE=1
// Reflect.construct(Foo, [], Base) makes new.target inside Foo be Base, so new.target?.() calls Base.
function Base(this: any) { console.log("base", new.target === undefined); return 1; }
function Foo(this: any) { console.log("foo", new.target === Base); console.log(new.target?.()); }
const o = Reflect.construct(Foo as any, [], Base as any);
console.log(Object.getPrototypeOf(o) === Base.prototype);
function Bar(this: any) { console.log(new.target?.()); }
Bar();
console.log("ok");
