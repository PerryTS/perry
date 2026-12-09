// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family objr: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_reflect_defprop() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={}; Reflect.defineProperty(h,'a',{value:s});
  s += "X";
  return () => (h.a);
}
try { R.push(['reflect_defprop', c_reflect_defprop()]); } catch (e) { R.push(['reflect_defprop', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
