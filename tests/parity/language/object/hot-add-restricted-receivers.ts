// One key-add site primed hot on extensible receivers, then fed frozen /
// sealed / non-extensible receivers of the same key list at the SAME site
// (one loop, so an inlining compiler cannot split the site): the add must be
// refused. The same for a class-field store on a frozen class instance: the
// class write guard no longer tests the frozen flag, the ShapeId does.
function mk(i: number): any { return { x: i }; }
const objs: any[] = [];
for (let i = 0; i < 2000; i++) objs.push(mk(i));
objs.push(Object.freeze(mk(1)), Object.seal(mk(2)), Object.preventExtensions(mk(3)), mk(4));
for (let i = 0; i < objs.length; i++) {
  const o = objs[i];
  try { o.z = i; } catch (e) { /* strict mode throws, sloppy ignores */ }
}
let s = 0; for (let i = 0; i < 2000; i++) s += objs[i].z;
const tail = objs.slice(2000).map((o: any) => ("z" in o) + ":" + Object.keys(o).join("")).join(" ");
class Cc { x: number = 0; y: any = null; set(v: number) { this.x = v; this.y = this; } }
const cs: any[] = [];
for (let i = 0; i < 500; i++) cs.push(new Cc());
cs.push(Object.freeze(new Cc()), Object.preventExtensions(new Cc()));
for (let i = 0; i < cs.length; i++) { try { cs[i].set(i + 1); } catch (e) { /* strict mode throws */ } }
let c = 0; for (let i = 0; i < 500; i++) c += cs[i].x;
console.log(s, tail, c, cs[500].x, cs[500].y === null, cs[501].x);
