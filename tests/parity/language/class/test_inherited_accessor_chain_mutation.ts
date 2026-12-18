class A {
  value = 2;
  get x() { return this.value; }
  set x(n: number) { this.value = n; }
}
class B extends A {}
class C extends B {
  read() { return super.x; }
  put(n: number) { super.x = n; }
}
function op(o:any, n:number) { console.log(o.x, o.x=n, o.x, o.value, Object.hasOwn(o,'x')); }
function strictWrite(o:any) { 'use strict'; try {o.x=9; console.log("wrote");} catch(e) {console.log(e instanceof TypeError);} }
const o:any = new C();
op(o,4);
Object.defineProperty(A.prototype,'x',{configurable:true,get(){return this.value+1;},set(n){this.value=2*n;}});
op(o,6);
o.put(7); console.log(o.read(), o.value);
Object.defineProperty(B.prototype,'x',{configurable:true,get(){return 44;}});
strictWrite(o);
delete (B.prototype as any).x;
op(o,2);
Object.setPrototypeOf(B.prototype, Object.freeze({get x(){ return this.value+3; },set x(n){this.value=n+3;}}));
op(o,5);
Object.setPrototypeOf(B.prototype, Object.freeze({x:10}));
strictWrite(o);
Object.setPrototypeOf(B.prototype, new Proxy({}, {get(t,k,r) {return r===o ? 11 : 0;}, set(t,k,v,r) {console.log("trap",k,v,r===o); return true;}}));
console.log(o.x, o.x=33);
Object.setPrototypeOf(B.prototype,A.prototype);
delete (A.prototype as any).x;
op(o,10);
