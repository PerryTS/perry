async function af(){} const r=[]; const t=(n,f)=>{let v;try{v=f();}catch(e){v=e.constructor.name;} r.push(n+"="+String(v));};
const AP=Object.getPrototypeOf(af);
t("acc",()=>{Object.defineProperty(AP,"zed",{get(){return this===af},configurable:true});return af.zed;});
t("rel",()=>{Object.setPrototypeOf(AP,{yed:6,prototype:7});return af.yed+","+af["yed"];});
t("relp",()=>af.prototype);t("call",()=>typeof af.call);
console.log(r.join(" "));
