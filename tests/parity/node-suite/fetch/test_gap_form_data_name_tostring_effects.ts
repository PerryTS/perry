// A FormData operation runs program code: ToString of its arguments and the
// callback of forEach. What that code writes is seen after the call.
let g: any = 0;
const key = (n: number): any => ({ toString() { g = n; return "a"; } });
const fd = new FormData();
g = 0; fd.append(key(1), "x"); console.log("direct append", g, g + 1);
g = 0; fd.append("b", key(2)); console.log("direct append value", g);
g = 0; fd.set(key(3), "y"); console.log("direct set", g);
g = 0; fd.get(key(4)); console.log("direct get", g);
g = 0; fd.has(key(5)); console.log("direct has", g);
g = 0; fd.getAll(key(13)); console.log("direct getAll", g, g + 1);
g = 0; fd.delete(key(14)); console.log("direct delete", g);
g = 0; FormData.prototype.get.call(fd, key(15)); console.log("call get", g);
const getAll: any = FormData.prototype.getAll, has: any = FormData.prototype.has;
g = 0; getAll.call(fd, key(16)); console.log("value getAll", g);
g = 0; Reflect.apply(has, fd, [key(17)]); console.log("value has", g);
g = 0; fd.forEach(() => { g = 6; }); console.log("direct forEach", g);
g = 0; FormData.prototype.append.call(fd, key(7), "x"); console.log("call append", g);
g = 0; FormData.prototype.forEach.call(fd, () => { g = 8; }); console.log("call forEach", g);
const append: any = FormData.prototype.append, forEach: any = FormData.prototype.forEach, del: any = FormData.prototype.delete;
g = 0; append.call(fd, key(9), "x"); console.log("value append", g);
g = 0; forEach.apply(fd, [() => { g = 10; }]); console.log("value forEach", g);
g = 0; Reflect.apply(del, fd, [key(11)]); console.log("value delete", g);
const bound = append.bind(fd); g = 0; bound(key(12), "x"); console.log("bound append", g);
function inner() { let h: any = 0; const k: any = { toString() { h = "s"; return "a"; } }; fd.append(k, "x"); const c = h; h = 0; append.call(fd, k, "x"); return c + 1 + h; }
console.log("local", inner());
