// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family err: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_error_msg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Error(s);
  s += "X";
  return () => (h.message);
}
try { R.push(['error_msg', c_error_msg()]); } catch (e) { R.push(['error_msg', () => 'THROW ' + (e && e.message)]); }
function c_typeerror_msg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new TypeError(s);
  s += "X";
  return () => (h.message);
}
try { R.push(['typeerror_msg', c_typeerror_msg()]); } catch (e) { R.push(['typeerror_msg', () => 'THROW ' + (e && e.message)]); }
function c_aggregate_msg() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new AggregateError([],s);
  s += "X";
  return () => (h.message);
}
try { R.push(['aggregate_msg', c_aggregate_msg()]); } catch (e) { R.push(['aggregate_msg', () => 'THROW ' + (e && e.message)]); }
function c_error_cause() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Error('m',{cause:s});
  s += "X";
  return () => (h.cause);
}
try { R.push(['error_cause', c_error_cause()]); } catch (e) { R.push(['error_cause', () => 'THROW ' + (e && e.message)]); }
function c_throw_catch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let h; try{ throw s }catch(e){ h=e }
  s += "X";
  return () => (h);
}
try { R.push(['throw_catch', c_throw_catch()]); } catch (e) { R.push(['throw_catch', () => 'THROW ' + (e && e.message)]); }
function c_msg_assign() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Error('m'); h.message=s;
  s += "X";
  return () => (h.message);
}
try { R.push(['msg_assign', c_msg_assign()]); } catch (e) { R.push(['msg_assign', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
