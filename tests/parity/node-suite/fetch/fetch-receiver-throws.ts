// clone and textStream throw for a wrong receiver: the write after the call does
// not happen, and the catch block sees the value from before it.
const clone: any = Response.prototype.clone, rclone: any = Request.prototype.clone;
function run(f: any, receiver: any) { let g: any = 1; try { g = 2; f.call(receiver); g = 3; } catch (e: any) { return String(g) + " " + e.constructor.name; } return "no throw " + g; }
let m: any = 1;
try { m = 2; Response.prototype.clone.call({} as any); m = 3; } catch { console.log("module", m, m + 1); }
try { m = 4; clone.call(null); m = 5; } catch { console.log("module value", m); }
console.log(run(clone, {}), run(clone, undefined), run(rclone, {}), run(clone, new Response("a")));
const textStream: any = Response.prototype.textStream, blobTextStream: any = Blob.prototype.textStream;
console.log(run(textStream, {}), run(textStream, null), run(blobTextStream, {}), run(textStream, new Response("a")), run(blobTextStream, new Blob(["a"])));
const used = new Response("a"); used.text();
let n: any = 1; try { n = 2; used.clone(); n = 3; } catch { n = n + 10; } console.log("used body", n);
let q: any = 1; try { q = 2; used.textStream(); q = 3; } catch { q = q + 20; } console.log("used textStream", q);
const reader = new Blob(["h\u00e9"]).textStream().getReader();
reader.read().then((r: any) => console.log("blob textStream", typeof r.value, r.value, r.done));
