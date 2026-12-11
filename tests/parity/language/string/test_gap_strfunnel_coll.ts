// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family coll: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_map_val() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map(); h.set('k',s);
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['map_val', c_map_val()]); } catch (e) { R.push(['map_val', () => 'THROW ' + (e && e.message)]); }
function c_map_key() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map(); h.set(s,1);
  s += "X";
  return () => ([...h.keys()][0]);
}
try { R.push(['map_key', c_map_key()]); } catch (e) { R.push(['map_key', () => 'THROW ' + (e && e.message)]); }
function c_set_add() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Set(); h.add(s);
  s += "X";
  return () => ([...h][0]);
}
try { R.push(['set_add', c_set_add()]); } catch (e) { R.push(['set_add', () => 'THROW ' + (e && e.message)]); }
function c_map_ctor() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map([['k',s]]);
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['map_ctor', c_map_ctor()]); } catch (e) { R.push(['map_ctor', () => 'THROW ' + (e && e.message)]); }
function c_set_ctor() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const a=[s]; const h=new Set(a);
  s += "X";
  return () => ([...h][0]);
}
try { R.push(['set_ctor', c_set_ctor()]); } catch (e) { R.push(['set_ctor', () => 'THROW ' + (e && e.message)]); }
function c_weakmap_val() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const o={}; const h=new WeakMap(); h.set(o,s);
  s += "X";
  return () => (h.get(o));
}
try { R.push(['weakmap_val', c_weakmap_val()]); } catch (e) { R.push(['weakmap_val', () => 'THROW ' + (e && e.message)]); }
function c_map_groupby() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Map.groupBy([1],()=>s);
  s += "X";
  return () => ([...h.keys()][0]);
}
try { R.push(['map_groupby', c_map_groupby()]); } catch (e) { R.push(['map_groupby', () => 'THROW ' + (e && e.message)]); }
function c_obj_groupby() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Object.groupBy([s],v=>'k');
  s += "X";
  return () => (h.k[0]);
}
try { R.push(['obj_groupby', c_obj_groupby()]); } catch (e) { R.push(['obj_groupby', () => 'THROW ' + (e && e.message)]); }
function c_map_get_alias() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Map(); h.set('k',s); let t=h.get('k'); t+='Y';
  s += "X";
  return () => (h.get('k'));
}
try { R.push(['map_get_alias', c_map_get_alias()]); } catch (e) { R.push(['map_get_alias', () => 'THROW ' + (e && e.message)]); }
function c_array_from_set() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Array.from(new Set([s]));
  s += "X";
  return () => (h[0]);
}
try { R.push(['array_from_set', c_array_from_set()]); } catch (e) { R.push(['array_from_set', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
