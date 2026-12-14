// The compiler implements these names itself: the page is not asked for them.
declare function gc(): void;
console.log(typeof gc, gc());
console.log("collected");
