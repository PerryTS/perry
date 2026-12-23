// Nothing in the program can replace these: `typeof` is a constant. A name that is not the global is read.
console.log(typeof fetch === "function", typeof setTimeout, typeof (structuredClone), typeof Math.min, typeof Number.parseFloat, typeof Promise.all, typeof Array.prototype.slice);
console.log(typeof Math.PI, typeof (Math as any).nope, typeof (Array.prototype as any).nope, typeof Math);
function local(fetch: any) { return typeof fetch; }
function member(Math: any) { return typeof Math.min; }
{ const setTimeout = 1; console.log(typeof setTimeout); }
console.log(local(3), member({ min: "s" }), member({}));
if (typeof fetch === "function" && typeof Math.min === "function") console.log("both");
