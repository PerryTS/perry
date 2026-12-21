// Several objects reach one getOwnPropertyDescriptors call: each gives its own
// map, and a key is read from the map of the object that has it.
class A { get a() { return "Aa"; } get both() { return "Aboth"; } }
class B { get b() { return "Bb"; } get both() { return "Bboth"; } }
function list(o: any): string {
  const ds: any = Object.getOwnPropertyDescriptors(o);
  const out: string[] = [];
  for (const key in ds) out.push(key + "=" + (ds[key].get ? ds[key].get.call(null) : typeof ds[key].value));
  return out.join() + " a:" + typeof ds.a + " b:" + typeof ds.b;
}
console.log(list(A.prototype));
console.log(list(B.prototype));
console.log(list({ lit: 1, get g() { return "g"; } }));
const px = new Proxy(A.prototype, {
  ownKeys(t) { console.log("ownKeys"); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, k) { console.log("gopd", String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
});
console.log(list(px));
console.log(list("xy"));
console.log(list([7]));
try { list(null); } catch (e) { console.log((e as Error).constructor.name); }
const f: any = [Object.getOwnPropertyDescriptors][0];
const viaValue: any = f(B.prototype);
for (const key in viaValue) console.log(key, typeof viaValue[key].get, typeof viaValue[key].value);
