// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family user: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_dyn_cap() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function cap(x){ return ()=>x } const k=Math.random()>2?null:cap; const h=k(s);
  s += "X";
  return () => (h());
}
try { R.push(['dyn_cap', c_dyn_cap()]); } catch (e) { R.push(['dyn_cap', () => 'THROW ' + (e && e.message)]); }
function c_method_cap() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const o={cap(x){ return ()=>x }}; const h=o.cap(s);
  s += "X";
  return () => (h());
}
try { R.push(['method_cap', c_method_cap()]); } catch (e) { R.push(['method_cap', () => 'THROW ' + (e && e.message)]); }
function c_arrow_cap() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const cap=(x)=>()=>x; const h=cap(s);
  s += "X";
  return () => (h());
}
try { R.push(['arrow_cap', c_arrow_cap()]); } catch (e) { R.push(['arrow_cap', () => 'THROW ' + (e && e.message)]); }
function c_async_cap() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  async function f(x){ await 0; return x } const h=f(s);
  s += "X";
  return () => (h);
}
try { R.push(['async_cap', c_async_cap()]); } catch (e) { R.push(['async_cap', () => 'THROW ' + (e && e.message)]); }
function c_ctor_this() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function K(x){ this.x=x } const h=new K(s);
  s += "X";
  return () => (h.x);
}
try { R.push(['ctor_this', c_ctor_this()]); } catch (e) { R.push(['ctor_this', () => 'THROW ' + (e && e.message)]); }
function c_id_dyn() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const id=Math.random()>2?null:(x=>x); let t=id(s); const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['id_dyn', c_id_dyn()]); } catch (e) { R.push(['id_dyn', () => 'THROW ' + (e && e.message)]); }
function c_id_dyn_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const id=Math.random()>2?null:(x=>x); let t=id(s); for(let i=0;i<N;i++) t+='Q'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['id_dyn_append', c_id_dyn_append()]); } catch (e) { R.push(['id_dyn_append', () => 'THROW ' + (e && e.message)]); }
function c_param_append() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function f(p){ for(let i=0;i<N;i++) p+='Q'; return p } const h=f(s);
  s += "X";
  return () => (s);
}
try { R.push(['param_append', c_param_append()]); } catch (e) { R.push(['param_append', () => 'THROW ' + (e && e.message)]); }
function c_closure_set() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let v; const set=(x)=>{v=x}; set(s);  const h=0;
  s += "X";
  return () => (v);
}
try { R.push(['closure_set', c_closure_set()]); } catch (e) { R.push(['closure_set', () => 'THROW ' + (e && e.message)]); }
function c_super_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  class A{constructor(x){this.x=x}} class B extends A{constructor(x){super(x)}} const h=new B(s);
  s += "X";
  return () => (h.x);
}
try { R.push(['super_arg', c_super_arg()]); } catch (e) { R.push(['super_arg', () => 'THROW ' + (e && e.message)]); }
function c_spread_call() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function f(...a){return a} const h=f(...[s]);
  s += "X";
  return () => (h[0]);
}
try { R.push(['spread_call', c_spread_call()]); } catch (e) { R.push(['spread_call', () => 'THROW ' + (e && e.message)]); }
function c_tagged_tpl() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function tag(q,...v){ return v } const h=tag`a${s}b`;
  s += "X";
  return () => (h[0]);
}
try { R.push(['tagged_tpl', c_tagged_tpl()]); } catch (e) { R.push(['tagged_tpl', () => 'THROW ' + (e && e.message)]); }
function c_getter_ret() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const o={get g(){ return s }}; let t=o.g; const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['getter_ret', c_getter_ret()]); } catch (e) { R.push(['getter_ret', () => 'THROW ' + (e && e.message)]); }
function c_append_value() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=(s+='Q'); const h=()=>t;
  s += "X";
  return () => (h());
}
try { R.push(['append_value', c_append_value()]); } catch (e) { R.push(['append_value', () => 'THROW ' + (e && e.message)]); }
function c_append_value_arg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const keep=[]; function f(x){ keep.push(()=>x) } f(s+='Q'); const h=0;
  s += "X";
  return () => (keep[0]());
}
try { R.push(['append_value_arg', c_append_value_arg()]); } catch (e) { R.push(['append_value_arg', () => 'THROW ' + (e && e.message)]); }
function c_captured_acc() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let acc=''; const add=x=>{acc+=x}; for(let i=0;i<N;i++) add('ab'); const snap=new Error(acc); add('Z'); const h=0;
  s += "X";
  return () => (snap.message);
}
try { R.push(['captured_acc', c_captured_acc()]); } catch (e) { R.push(['captured_acc', () => 'THROW ' + (e && e.message)]); }
function c_cmp_read() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let n=0; if(s!=='') n++; if(s) n++; const h=n;
  s += "X";
  return () => (h);
}
try { R.push(['cmp_read', c_cmp_read()]); } catch (e) { R.push(['cmp_read', () => 'THROW ' + (e && e.message)]); }
function c_length_read() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.length;
  s += "X";
  return () => (h);
}
try { R.push(['length_read', c_length_read()]); } catch (e) { R.push(['length_read', () => 'THROW ' + (e && e.message)]); }
function c_return_acc() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  function mk(){ let a=''; for(let i=0;i<N;i++) a+='ab'; return a } let t=mk(); const e=new Error(t); t+='Z'; const h=0;
  s += "X";
  return () => (e.message);
}
try { R.push(['return_acc', c_return_acc()]); } catch (e) { R.push(['return_acc', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
