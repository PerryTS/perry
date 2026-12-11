// async_kind_get fixture part 1: every first read happens before the program names any async kind intrinsic.
const r=[]; const t=(n,f)=>{let v;try{v=f();}catch(e){v=e.constructor.name;} r.push(n+"="+String(v));};
const P=["proto","type"].join(""), C=["con","structor"].join("");
async function af(){} const ar=async(x)=>x; const ms={async m(){}}; class K{async m(){} static async s(){}}
async function* ag(){} function* g(){}
t("ctor-first",()=>af[C].name);
t("p",()=>[af[P],ar.prototype,ms.m[P],new K().m[P],K.s[P]].map(String).join());
t("gens",()=>typeof g[P]+(g[P]===g.prototype)+typeof ag[P]+(ag[P]===ag.prototype)+(Object.getPrototypeOf(g[P])===Object.getPrototypeOf(g)[P]));
t("ctors",()=>[ar,ms.m,ag,g].map(f=>f[C].name).join());
t("in/own",()=>[P in af,af.hasOwnProperty(P),P in g,g.hasOwnProperty(P)].join());
// own property shadowing, data / accessor / delete
async function b1(){} async function b2(){}
t("own",()=>{b1[P]=3;return b1[P]+","+af[P];});
t("ownacc",()=>{Object.defineProperty(b2,P,{get(){return this===b2},configurable:true});return b2[P]+","+af[P];});
t("del",()=>{delete b1[P];delete b2[P];return b1[P]+","+b2[P];});
// relinked receivers
async function s1(){} async function s2(){} async function s3(){}
t("setp",()=>{Object.setPrototypeOf(s1,{prototype:8,q:9});return s1[P]+","+s1.q+","+af[P];});
t("setacc",()=>{Object.setPrototypeOf(s2,{get prototype(){return this===s2}});return s2[P]});
t("null",()=>{Object.setPrototypeOf(s3,null);return s3[P]+","+s3[C];});
// writes to the kind prototype, after the reads above
const AP=Object.getPrototypeOf(af);
t("add",()=>{AP[P]=4;return [af[P],ar[P],s1[P],s3[P],(()=>1)[P]].join();});
t("ap-del",()=>{delete AP[P];return af[P]+","+ar[P];});
t("ap-acc",()=>{Object.defineProperty(AP,P,{get(){return this===af},configurable:true});return af[P]+","+ar[P];});
t("ap-acc-recv",()=>Reflect.get(af,P,ar));
t("ap-del2",()=>{delete AP[P];return af[P];});
t("back",()=>{Object.setPrototypeOf(s3,AP);return s3[P]+","+s3[C].name;});
t("ap-relink",()=>{Object.setPrototypeOf(AP,{prototype:6,zed:7});return af[P]+","+ar[P]+","+af.zed;});
t("gen-unaffected",()=>(g[P]===g.prototype)+","+typeof ag[P]);
console.log(r.join("\n"));
