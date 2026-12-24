// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family prom: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_resolve() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Promise.resolve(s);
  s += "X";
  return () => (h);
}
try { R.push(['resolve', c_resolve()]); } catch (e) { R.push(['resolve', () => 'THROW ' + (e && e.message)]); }
function c_executor() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Promise(r=>r(s));
  s += "X";
  return () => (h);
}
try { R.push(['executor', c_executor()]); } catch (e) { R.push(['executor', () => 'THROW ' + (e && e.message)]); }
function c_reject() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Promise.reject(s).catch(e=>e);
  s += "X";
  return () => (h);
}
try { R.push(['reject', c_reject()]); } catch (e) { R.push(['reject', () => 'THROW ' + (e && e.message)]); }
function c_withresolvers() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const w=Promise.withResolvers(); w.resolve(s); const h=w.promise;
  s += "X";
  return () => (h);
}
try { R.push(['withresolvers', c_withresolvers()]); } catch (e) { R.push(['withresolvers', () => 'THROW ' + (e && e.message)]); }
function c_then_ret() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Promise.resolve(1).then(()=>s);
  s += "X";
  return () => (h);
}
try { R.push(['then_ret', c_then_ret()]); } catch (e) { R.push(['then_ret', () => 'THROW ' + (e && e.message)]); }
function c_all() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Promise.all([s]).then(a=>a[0]);
  s += "X";
  return () => (h);
}
try { R.push(['all', c_all()]); } catch (e) { R.push(['all', () => 'THROW ' + (e && e.message)]); }
function c_allsettled() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=Promise.allSettled([s]).then(a=>a[0].value);
  s += "X";
  return () => (h);
}
try { R.push(['allsettled', c_allsettled()]); } catch (e) { R.push(['allsettled', () => 'THROW ' + (e && e.message)]); }
function c_async_ret() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=(async()=>s)();
  s += "X";
  return () => (h);
}
try { R.push(['async_ret', c_async_ret()]); } catch (e) { R.push(['async_ret', () => 'THROW ' + (e && e.message)]); }
function c_late_resolve() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let r; const h=new Promise(x=>{r=x}); r(s);
  s += "X";
  return () => (h);
}
try { R.push(['late_resolve', c_late_resolve()]); } catch (e) { R.push(['late_resolve', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
