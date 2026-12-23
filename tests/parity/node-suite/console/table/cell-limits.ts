// #17629: a cell shows at most three items of a list and never breaks its line,
// and `properties` must be an array.
const t=(d:any,p?:any)=>{try{console.table(d,p)}catch(e:any){console.log(e.name,e.code,e.message)}};
t([{a:[1,2,3,4,5]}]);
t([[[1,2,3,4],"x"]]);
t([{a:new Set([1,2,3,4,5]),b:new Map([[1,2],[2,3],[3,4],[4,5]])}]);
t([{a:new Uint8Array(5)}]);t([{a:Buffer.from("hello")}]);
t([{a:[1,,,,5,6,7]}]);
t([{a:{x:"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",y:"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}}]);
t([{a:["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","c"]}]);
t(new Map([[[1,2,3,4],{a:1}]]));t(new Set([[1,2,3,4,5]]));
t([{a:"l1\nl2",b:"x".repeat(200)}]);
t([{a:Object.assign([1,2,3,4],{k:1})}]);
for(const p of [null,"a",5,{},undefined,false,()=>1,new Set(["a"]),[],["a"]]) {console.log(typeof p); t([{a:1}],p);t(5,p);}
t([{a:[[1,2],[3]]}]);t([{a:[undefined,null,"s",{b:1}]}]);t([{a:new ArrayBuffer(4)}]);
class Lone {}
Object.defineProperty(Lone, "name", { value: "\ud800L" });
try { console.table([{ a: 1 }], new Lone() as any); } catch (e: any) { console.log(JSON.stringify(e.message)); }
