// `delete` through an optional chain removes the method from the built-in namespace.
console.log(delete (globalThis as any)?.JSON.parse);
try { console.log(JSON.parse("1")); } catch (e: any) { console.log(e.name); }
console.log(delete (globalThis as any)?.Math?.max, delete (Object as any)?.["keys"]);
try { console.log(Math.max(1, 2)); } catch (e: any) { console.log(e.name); }
try { console.log(Object.keys({ a: 1 })); } catch (e: any) { console.log(e.name); }
