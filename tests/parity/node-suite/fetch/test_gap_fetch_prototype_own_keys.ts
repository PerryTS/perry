// Headers, Blob, Response and FormData operations and attributes are
// enumerable, in node's own-key order: for-in and Object.keys list them.
const names = (o: any) => { const r: string[] = []; for (const k in o) r.push(k); return r.join(); };
console.log(names(new Headers())); console.log(names(Headers.prototype)); console.log(Object.keys(Blob.prototype).join()); console.log(names(new Blob(["a"])));
console.log(names(new Response("a"))); console.log(Object.keys(FormData.prototype).join());
for (const k in new Headers({ a: "b" })) if (k === "get") console.log("get listed");
