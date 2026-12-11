const f=async()=>1;
const C=["con","structor"].join("");
console.log(f[C].name, f.constructor.name, f[C]===Object.getPrototypeOf(f).constructor);
