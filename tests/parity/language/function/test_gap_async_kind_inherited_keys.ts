async function af(){} async function* ag(){} function* g(){}
const r=[]; const t=(n,f)=>{let v;try{v=f();}catch(e){v=e.constructor.name;} r.push(n+"="+String(v));};
const c=["con","structor"].join("");
t("ctor",()=>af[c].name); t("ctor2",()=>ag[c].name);t("ctor3",()=>g[c].name);
t("caller",()=>af.caller); t("args",()=>af["argu"+"ments"]);t("tag",()=>af[Symbol.toStringTag]);t("ts",()=>typeof af.toString);t("zed",()=>af.zed);
t("in",()=>"zed" in af);t("inc",()=>c in af);
console.log(r.join(" "));
