async function af(){} async function bf(){} async function cf(){} async function df(){}
const k=["proto","type"].join(""); const r=[]; const t=(n,f)=>{let v;try{v=f();}catch(e){v=e.constructor.name;} r.push(n+"="+String(v));};
t("unborn",()=>af[k]);
// own property shadows
t("own",()=>{bf[k]=3;return bf[k]+","+af[k];});
t("ownacc",()=>{Object.defineProperty(cf,k,{get(){return this===cf},configurable:true});return cf[k]+","+af[k];});
t("del",()=>{delete bf[k];delete cf[k];return bf[k]+","+cf[k];});
// relink receiver before any birth of the kind prototype
t("setp",()=>{Object.setPrototypeOf(df,{prototype:8,q:9});return df[k]+","+df.q+","+af[k];});
t("setnull",()=>{Object.setPrototypeOf(df,null);return df[k]+","+df.q;});
t("back",()=>{Object.setPrototypeOf(df,Object.getPrototypeOf(af));return df[k]+","+af[k];});
console.log(r.join(" "));
