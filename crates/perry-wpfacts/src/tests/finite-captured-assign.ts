function retain(v: any) { return () => v; }
const readAssign = retain(Object.assign);
const readId = retain((target: any, source: any) => target);
class First { tag() { return 1; } }
class Second { tag() { return 2; } }
const target = { payload: new First() };
const source = { payload: new Second() };
const unrelated = { payload: new First() };
readAssign()(unrelated, source);
readId()(target, source);
console.log(target.payload.tag(), unrelated.payload.tag());
