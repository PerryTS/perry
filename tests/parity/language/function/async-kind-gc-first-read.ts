// the first read builds the realm objects while the function, the key and the receiver are young
const keep=[];function mk(i){const o={i};return async function(){return o;}}
let bad=0;for(let i=0;i<200000;i++){const f=mk(i);const k="pro"+(i&1?"totype":"totypf")+(i&2?"":"");keep[i&1023]={f,k};if(f[k]!==undefined)bad++;}
const f=mk(1);console.log(bad,f["con"+"structor"].name,keep.length);f().then(o=>console.log(o.i));
