// The compiler implements these names itself: the page is not asked for them.
declare function gc(value?: any): void;
console.log(typeof gc, gc());
console.log("collected");
gc(console.log("gc argument"));
