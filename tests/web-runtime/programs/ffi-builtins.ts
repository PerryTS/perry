// The compiler implements these names itself: the page is not asked for them.
declare function gc(value?: any): void;
console.log(typeof gc, gc());
console.log("collected");
gc(console.log("gc argument"));
declare function clearTimeout(id?: any): any;
declare function clearInterval(id?: any): any;
declare function clearImmediate(id?: any): any;
console.log(clearTimeout(), clearInterval(), clearImmediate());
