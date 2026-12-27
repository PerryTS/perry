// A function that a private getter returns is called with the receiver as `this`.
class P{ #v=5; get #h(){return function(this:any,x:any){return [this instanceof P,this&&this.#v,x].join()}} static get #s(){return (x:any)=>'s'+x} get #bad(){return 3} call(){return this.#h(1)} other(o:any){return o.#h(2)} st(){return P.#s(4)} sp(){return this.#h(...[7])} b(){return this.#bad()} opt(o:any){return o?.#h(9)} rd(){const f=this.#h;return f.call(this,3)}}
class Q extends P{}
const T=(f:any)=>{try{return f()}catch(e:any){return e.name+': '+e.message}};
for(const o of [new P(),new Q()]) for(const m of ['call','st','sp','b','rd']) console.log(m,T(()=>(o as any)[m]())); console.log(T(()=>new P().other(new Q())),T(()=>new P().opt(new P())),T(()=>new P().other({})));
