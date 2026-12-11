// @ts-nocheck
// for-in over table receivers whose key column the loop holds in place (FORINSNAP): delete, re-add,
// add, growth, compaction, prototype changes, nested loops and GC churn during the loop.
const KS = (process.argv[5] || "a,b,c,d,e").split(",");
function mk(ks){const o={};for(const k of ks)o[k]=k.length+k.charCodeAt(0);return o;}
function run(name, f){const r=[];for(let i=0;i<3;i++)r.push(f());console.log(name, r.join(" | "));}
run("del_unvisited", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k+o[k]);if(k==="a")delete o.d;}return r.join(",");});
run("del_visited", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="c")delete o.a;}return r.join(",")+"/"+Object.keys(o);});
run("del_current", ()=>{const o=mk(KS);const r=[];for(const k in o){delete o[k];r.push(k+o[k]);}return r.join(",")+"/"+Object.keys(o).length;});
run("del_readd", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k+o[k]);if(k==="a"){delete o.c;o.c=1;}}return r.join(",");});
run("del_readd_other", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="a"){delete o.c;o.x=1;o.c=2;}}return r.join(",")+"/"+Object.keys(o);});
run("del_readd_grow", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="a"){delete o.c;for(let i=0;i<20;i++)o["z"+i]=i;o.c=3;}}return r.join(",")+"/"+Object.keys(o).length;});
run("del_two_readd", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="a"){delete o.b;delete o.d;o.d=4;}}return r.join(",");});
run("add_nogrow", ()=>{const o=mk(["a","b"]);const r=[];for(const k in o){r.push(k);o["n"+k]=1;}return r.join(",")+"/"+Object.keys(o);});
run("add_grow", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);for(let i=0;i<30;i++)o[k+i]=i;}return r.join(",")+"/"+Object.keys(o).length;});
run("compact_mid", ()=>{const ks=[];for(let i=0;i<30;i++)ks.push("k"+i);const o=mk(ks);const r=[];let j=0;for(const k in o){r.push(k);if(j++===2){for(let i=3;i<20;i++)delete o["k"+i];for(let i=0;i<40;i++)o["m"+i]=i;o.k10=5;}}return r.join(",");});
run("prior_delete", ()=>{const o=mk(KS);delete o.b;o.f=6;const r=[];for(const k in o){r.push(k+o[k]);if(k==="a"){delete o.e;o.b=1;}}return r.join(",");});
run("proto_change", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="b")Object.setPrototypeOf(o,{pz:1,a:2});}return r.join(",");});
run("proto_add", ()=>{const P={};const o=Object.create(P);for(const k of KS)o[k]=1;const r=[];for(const k in o){r.push(k);if(k==="b")P.q=1;}return r.join(",");});
run("proto_before", ()=>{const P={pq:1};const o=Object.create(P);for(const k of KS)o[k]=1;const r=[];for(const k in o)r.push(k);return r.join(",");});
run("nested_inner_del", ()=>{const o=mk(KS);const r=[];for(const k in o){for(const j in o){r.push(k+j);if(j==="d")delete o.e;}}return r.join(",");});
run("nested_outer_del", ()=>{const o=mk(KS);const r=[];for(const k in o){if(k==="b")delete o.c;let s="";for(const j in o)s+=j;r.push(k+":"+s);}return r.join(",");});
run("nested_readd", ()=>{const o=mk(KS);const r=[];for(const k in o){let s="";for(const j in o){s+=j;if(k==="a"&&j==="a"){delete o.c;o.c=9;}}r.push(k+":"+s);}return r.join(",");});
run("nonenum_mid", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k);if(k==="a")Object.defineProperty(o,"c",{enumerable:false});}return r.join(",");});
run("accessor_mid", ()=>{const o=mk(KS);const r=[];for(const k in o){r.push(k+o[k]);if(k==="a")Object.defineProperty(o,"d",{get(){return 77;},enumerable:true});}return r.join(",");});
run("nonenum_before", ()=>{const o=mk(KS);Object.defineProperty(o,"c",{enumerable:false,value:3});const r=[];for(const k in o){r.push(k);if(k==="a")delete o.d;}return r.join(",");});
run("int_keys", ()=>{const o={};for(const k of ["x","2","b","1","10","a"])o[k]=k;const r=[];for(const k in o){r.push(k);if(k==="1")delete o.b;}return r.join(",");});
run("big_dict", ()=>{const o={};for(let i=0;i<100;i++)o["p"+i]=i;let s=0,c=0;for(const k in o){s+=o[k];c++;if(k==="p5"){delete o.p50;delete o.p60;o.p50=1;}}return c+":"+s;});
run("layout_to_table", ()=>{const o={a:1,b:2,c:3};const r=[];for(const k in o){r.push(k);if(k==="a"){o[KS[4]]=5;delete o.c;}}return r.join(",")+"/"+Object.keys(o);});
run("layout_delete_base", ()=>{const o={a:1,b:2,c:3};delete o.a;o[KS[3]]=4;o[KS[4]]=5;const r=[];for(const k in o){r.push(k+o[k]);if(k==="b"){delete o.d;o.d=8;}}return r.join(",");});
run("layout_delete_base2", ()=>{const o={a:1,b:2,c:3};delete o.a;o[KS[3]]=4;const r=[];for(const k in o){r.push(k+o[k]);}return r.join(",");});
run("null_proto", ()=>{const o=Object.create(null);for(const k of KS)o[k]=1;const r=[];for(const k in o){r.push(k);if(k==="b"){delete o.d;o.d=2;}}return r.join(",");});
run("frozen", ()=>{const o=Object.freeze(mk(KS));const r=[];for(const k in o)r.push(k+o[k]);return r.join(",");});
run("gc_churn", ()=>{const o=mk(KS);const r=[];let junk=[];for(const k in o){for(let i=0;i<20000;i++)junk.push({i,s:"x"+i});junk=[];for(let i=0;i<40;i++)o[k+"_"+i]=i;r.push(k+o[k]);}return r.join(",")+"/"+Object.keys(o).length;});
run("gc_churn_del", ()=>{const o=mk(KS);const r=[];for(const k in o){if(k==="a"){delete o.c;let j=[];for(let i=0;i<50000;i++)j.push([i]);o.c=3;}r.push(k);}return r.join(",");});
run("proxy", ()=>{const o=mk(KS);const p=new Proxy(o,{});const r=[];for(const k in p){r.push(k);if(k==="a")delete o.c;}return r.join(",");});
run("array", ()=>{const a=[1,2,3];a.x=1;const r=[];for(const k in a){r.push(k);if(k==="0")a.pop();}return r.join(",");});
run("typed", ()=>{const a=new Uint8Array(3);const r=[];for(const k in a)r.push(k);return r.join(",");});
run("string_obj", ()=>{const r=[];for(const k in new String("ab"))r.push(k);return r.join(",");});
run("sum_plain", ()=>{let s=0;for(let n=0;n<50;n++){const o=mk(KS);for(const k in o)s+=o[k];}return s;});
