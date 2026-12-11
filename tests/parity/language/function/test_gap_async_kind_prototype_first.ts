async function af(){} async function bf(){} const ar=async()=>1; const ms={async m(){}}; async function* ag(){}
const k=["proto","type"].join("");
const r=[]; const t=(n,f)=>{let v;try{v=f();}catch(e){v=e.constructor.name;} r.push(n+"="+String(v));};
// nothing born
t("1",()=>af[k]); t("2",()=>ar.prototype); t("3",()=>ms.m[k]); t("4",()=>typeof ag[k]);
t("5",()=>k in af); t("6",()=>af.hasOwnProperty(k));
console.log(r.join(" "));
