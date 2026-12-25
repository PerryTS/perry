// A default export of an interface is erased as well: this entry is CommonJS (#18079).
export default interface Named { name: string }
process.nextTick(() => console.log("tick"));
Promise.resolve().then(() => console.log("promise"));
