async function af(){} const r=[]; const t=(n,f)=>{let v;try{v=f();}catch(e){v=e.constructor.name;} r.push(n+"="+String(v));};
const c=["con","structor"].join("");
t("u1",()=>af[c].name); t("u2",()=>af[c].name); t("zed",()=>af.zed); t("zed2",()=>af.zed);t("u3",()=>af[c].name);
const AP=Object.getPrototypeOf(af);
t("b",()=>af[c].name);t("bi",()=>AP[c].name);t("bs",()=>af.constructor===AP.constructor);t("inst",()=>af instanceof AP.constructor);
console.log(r.join(" "));
