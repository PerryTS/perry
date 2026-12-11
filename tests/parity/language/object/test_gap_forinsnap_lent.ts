// @ts-nocheck
// for-in over a table receiver whose key column a loop took in place (FORINSNAP lent bit):
// delete + re-add after and inside loops, sequential and nested loops after deletes, growth,
// compaction, spread clones and GC moves of a lent table; tables with non-enumerable entries and hidden names.
const KS = "a,b,c,d,e".split(",");
function mk(ks){const o={};for(const k of ks)o[k]=k.length+k.charCodeAt(0);return o;}
function run(name, f){const r=[];for(let i=0;i<3;i++)r.push(f());console.log(name, r.join(" | "));}
function ks(o){let s="";for(const k in o)s+=k;return s;}
run("lent_then_del_readd", ()=>{const o=mk(KS);const a=ks(o);delete o.b;o.b=2;return a+"/"+ks(o)+"/"+Object.keys(o);});
run("lent_loop_del_readd", ()=>{const o=mk(KS);ks(o);const r=[];for(const k in o){r.push(k+o[k]);if(k==="a"){delete o.d;o.d=1;}}return r.join(",");});
run("lent_twice_del_readd", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="a"){delete o.c;o.c=3;}}for(const k in o){r.push(k);if(k==="b"){delete o.e;o.e=5;}}return r.join(",")+"/"+Object.keys(o);});
run("seq_after_del", ()=>{const o=mk(KS);const r=[ks(o)];delete o.c;r.push(ks(o));delete o.a;r.push(ks(o));o.c=1;r.push(ks(o));o.a=2;r.push(ks(o));return r.join("/");});
run("seq_loop_del_each", ()=>{const o=mk(KS);const r=[];for(let n=0;n<4;n++){let s="";for(const k in o){s+=k;if(s.length===2){delete o[k];o[k]=n;}}r.push(s);}return r.join("/")+"/"+Object.keys(o);});
run("nested_after_del", ()=>{const o=mk(KS);ks(o);delete o.b;const r=[];for(const k in o){let s="";for(const j in o){s+=j;if(k==="c"&&j==="d"){delete o.e;o.e=1;}}r.push(k+":"+s);}return r.join(",");});
run("nested_inner_lends_del", ()=>{const o=mk(KS);const r=[];for(const k in o){let s="";for(const j in o){s+=j;if(j==="e"&&k==="a")delete o.b;}let t="";for(const j in o){t+=j;if(k==="c"&&j==="a"){delete o.d;o.d=4;}}r.push(k+":"+s+":"+t);}return r.join(",");});
run("nested_three", ()=>{const o=mk(KS);const r=[];for(const a in o)for(const b in o){let s="";for(const c in o){s+=c;if(a==="a"&&b==="b"&&c==="c"){delete o.d;o.d=0;}}if(b==="e")r.push(a+s);}return r.join(",");});
run("lent_grow_del", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="a"){for(let i=0;i<12;i++)o["g"+i]=i;let s="";for(const j in o){s+=j;if(j==="g3"){delete o.c;o.c=7;}}r.push(s);}}return r.join(",")+"/"+Object.keys(o).length;});
run("lent_compact_loop", ()=>{const o=mk(KS);ks(o);for(let i=0;i<20;i++){const k=KS[i%5];delete o[k];o[k]=i;}const r=[];for(const k in o){r.push(k+o[k]);if(r.length===1){delete o[KS[3]];o[KS[3]]=9;}}return r.join(",");});
run("lent_spread_clone", ()=>{const o=mk(KS);const r=[];for(const k in o){if(k==="a"){const c={...o};let s="";for(const j in c){s+=j;if(j==="b"){delete c.d;c.d=1;delete o.e;o.e=2;}}r.push(s+"|"+Object.keys(c));}r.push(k);}return r.join(",");});
run("lent_layout_base", ()=>{const o={a:1,b:2,c:3};delete o.a;o[KS[3]]=4;o[KS[4]]=5;ks(o);const r=[];for(const k in o){r.push(k+o[k]);if(k==="b"){delete o.c;o.c=6;}}return r.join(",")+"/"+ks(o);});
run("lent_gc_del", ()=>{const o=mk(KS);const r=[];for(const k in o){if(k==="b"){let j=[];for(let i=0;i<60000;i++)j.push({i});delete o.d;o.d=1;}r.push(k);}return r.join(",")+"/"+ks(o);});
run("lent_steady", ()=>{const o=mk(KS);ks(o);let s=0;for(let i=0;i<200;i++){const k=KS[i%5];delete o[k];o[k]=i;if(i%37===0)s+=ks(o).length;}return s+":"+ks(o);});
// table receivers with a non-enumerable entry that stays writable and configurable
run("nonenum_attr_only", ()=>{const o=mk(KS);Object.defineProperty(o,"c",{enumerable:false});return ks(o)+"/"+Object.keys(o);});
run("nonenum_new_wc", ()=>{const o=mk(KS);Object.defineProperty(o,"z",{value:1,enumerable:false,writable:true,configurable:true});return ks(o)+"/"+Object.keys(o);});
run("nonenum_defs", ()=>{const o=mk(KS);Object.defineProperties(o,{b:{enumerable:false},d:{enumerable:false}});return ks(o);});
run("nonenum_lent_del", ()=>{const o=mk(KS);Object.defineProperty(o,"b",{enumerable:false});const r=[];for(const k in o){r.push(k);if(k==="a"){delete o.d;o.d=1;}}return r.join(",");});
run("nonenum_back", ()=>{const o=mk(KS);Object.defineProperty(o,"c",{enumerable:false});ks(o);Object.defineProperty(o,"c",{enumerable:true});return ks(o);});
run("nonenum_loop_sum", ()=>{let s=0;for(let n=0;n<20;n++){const o=mk(KS);Object.defineProperty(o,"e",{enumerable:false});for(const k in o)s+=o[k];}return s;});
// tables whose general insert may hold a hidden name (TABLE_KEY_HIDDEN): symbol, index-like and internal-looking keys
run("hidden_symbol", ()=>{const o=mk(KS);o[Symbol("s")]=1;const r=[];for(const k in o){r.push(k);if(k==="a"){delete o.c;o.c=1;}}return r.join(",");});
run("hidden_index", ()=>{const o=mk(KS);o[7]=1;o["3"]=2;return ks(o)+"/"+Object.keys(o);});
run("hidden_define_enum", ()=>{const o=mk(KS);Object.defineProperty(o,"q",{value:1,enumerable:true,writable:true,configurable:true});const r=[];for(const k in o){r.push(k);if(k==="q"){delete o.a;o.a=0;}}return r.join(",");});
run("hidden_wasi", ()=>{const o=mk(KS);o["__wasi_x"]=1;o["__proto_like"]=2;return ks(o);});
