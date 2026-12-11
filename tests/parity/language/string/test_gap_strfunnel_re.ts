// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family re: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_exec_input() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const re=/a/g; const h=re.exec(s);
  s += "X";
  return () => (h.input);
}
try { R.push(['exec_input', c_exec_input()]); } catch (e) { R.push(['exec_input', () => 'THROW ' + (e && e.message)]); }
function c_exec_match() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const re=/a.*/; const h=re.exec(s);
  s += "X";
  return () => (h[0]);
}
try { R.push(['exec_match', c_exec_match()]); } catch (e) { R.push(['exec_match', () => 'THROW ' + (e && e.message)]); }
function c_match_input() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.match(/b/);
  s += "X";
  return () => (h.input);
}
try { R.push(['match_input', c_match_input()]); } catch (e) { R.push(['match_input', () => 'THROW ' + (e && e.message)]); }
function c_new_regexp_src() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new RegExp(s);
  s += "X";
  return () => (h.source);
}
try { R.push(['new_regexp_src', c_new_regexp_src()]); } catch (e) { R.push(['new_regexp_src', () => 'THROW ' + (e && e.message)]); }
function c_matchall() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=[...s.matchAll(/a.*/g)];
  s += "X";
  return () => (h[0][0]);
}
try { R.push(['matchall', c_matchall()]); } catch (e) { R.push(['matchall', () => 'THROW ' + (e && e.message)]); }
function c_replace_cb() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let h; s.replace(/a.*/, m=>{h=m; return m});
  s += "X";
  return () => (h);
}
try { R.push(['replace_cb', c_replace_cb()]); } catch (e) { R.push(['replace_cb', () => 'THROW ' + (e && e.message)]); }
function c_split() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=s.split('z');
  s += "X";
  return () => (h[0]);
}
try { R.push(['split', c_split()]); } catch (e) { R.push(['split', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
