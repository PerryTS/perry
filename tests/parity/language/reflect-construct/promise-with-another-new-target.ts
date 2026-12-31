// A promise built for another `new.target` reads the members of its own prototype.
function F(this: any) {} F.prototype = Object.create(Promise.prototype, { constructor: { value: F }, x: { value() { return 5 } } });
const q: any = Reflect.construct(Promise, [(r: any) => r(1)], F as any);
console.log(q.constructor === F, typeof q.x, typeof q.then, q.x && q.x(), q.y, typeof q.toString);
const n: any = Object.setPrototypeOf(Promise.resolve(1), null); console.log(n.then, n.constructor);
q.then((v: any) => console.log(v));
