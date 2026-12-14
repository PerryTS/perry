// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family arr: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_push() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[]; h.push(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['push', c_push()]); } catch (e) { R.push(['push', () => 'THROW ' + (e && e.message)]); }
function c_push_many() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[]; h.push(1,s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['push_many', c_push_many()]); } catch (e) { R.push(['push_many', () => 'THROW ' + (e && e.message)]); }
function c_unshift() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1]; h.unshift(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['unshift', c_unshift()]); } catch (e) { R.push(['unshift', () => 'THROW ' + (e && e.message)]); }
function c_splice() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1]; h.splice(0,0,s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['splice', c_splice()]); } catch (e) { R.push(['splice', () => 'THROW ' + (e && e.message)]); }
function c_fill() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Array(2).fill(s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['fill', c_fill()]); } catch (e) { R.push(['fill', () => 'THROW ' + (e && e.message)]); }
function c_of() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Array.of(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['of', c_of()]); } catch (e) { R.push(['of', () => 'THROW ' + (e && e.message)]); }
function c_concat() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].concat(s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['concat', c_concat()]); } catch (e) { R.push(['concat', () => 'THROW ' + (e && e.message)]); }
function c_with() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].with(0,s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['with', c_with()]); } catch (e) { R.push(['with', () => 'THROW ' + (e && e.message)]); }
function c_tospliced() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].toSpliced(0,0,s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['tospliced', c_tospliced()]); } catch (e) { R.push(['tospliced', () => 'THROW ' + (e && e.message)]); }
function c_new_array() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Array(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['new_array', c_new_array()]); } catch (e) { R.push(['new_array', () => 'THROW ' + (e && e.message)]); }
function c_map_cb() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1,2].map(()=>s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['map_cb', c_map_cb()]); } catch (e) { R.push(['map_cb', () => 'THROW ' + (e && e.message)]); }
function c_from_cb() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Array.from({length:2},()=>s);
  s += "X";
  return () => (h[1]);
}
try { R.push(['from_cb', c_from_cb()]); } catch (e) { R.push(['from_cb', () => 'THROW ' + (e && e.message)]); }
function c_flatmap() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].flatMap(()=>[s]);
  s += "X";
  return () => (h[0]);
}
try { R.push(['flatmap', c_flatmap()]); } catch (e) { R.push(['flatmap', () => 'THROW ' + (e && e.message)]); }
function c_push_call() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={length:0}; Array.prototype.push.call(h,s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['push_call', c_push_call()]); } catch (e) { R.push(['push_call', () => 'THROW ' + (e && e.message)]); }
function c_entries() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.entries({a:s});
  s += "X";
  return () => (h[0][1]);
}
try { R.push(['entries', c_entries()]); } catch (e) { R.push(['entries', () => 'THROW ' + (e && e.message)]); }
function c_values_iter() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const it=[s].values(); const h=it;
  s += "X";
  return () => (h.next().value);
}
try { R.push(['values_iter', c_values_iter()]); } catch (e) { R.push(['values_iter', () => 'THROW ' + (e && e.message)]); }
function c_reduce() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[1].reduce((a)=>a,s);
  s += "X";
  return () => (h);
}
try { R.push(['reduce', c_reduce()]); } catch (e) { R.push(['reduce', () => 'THROW ' + (e && e.message)]); }
function c_index_store_any() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[]; const i=Number('0'); h[i]=s;
  s += "X";
  return () => (h[0]);
}
try { R.push(['index_store_any', c_index_store_any()]); } catch (e) { R.push(['index_store_any', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
