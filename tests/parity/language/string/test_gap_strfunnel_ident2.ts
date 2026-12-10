// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family ident2: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_tostring() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s.toString(); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['tostring', c_tostring()]); } catch (e) { R.push(['tostring', () => 'THROW ' + (e && e.message)]); }
function c_String() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=String(s); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['String', c_String()]); } catch (e) { R.push(['String', () => 'THROW ' + (e && e.message)]); }
function c_template() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=`${s}`; t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['template', c_template()]); } catch (e) { R.push(['template', () => 'THROW ' + (e && e.message)]); }
function c_concat0() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s.concat(); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['concat0', c_concat0()]); } catch (e) { R.push(['concat0', () => 'THROW ' + (e && e.message)]); }
function c_slice0() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s.slice(0); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['slice0', c_slice0()]); } catch (e) { R.push(['slice0', () => 'THROW ' + (e && e.message)]); }
function c_lower() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s.toLowerCase(); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['lower', c_lower()]); } catch (e) { R.push(['lower', () => 'THROW ' + (e && e.message)]); }
function c_padstart() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s.padStart(1); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['padstart', c_padstart()]); } catch (e) { R.push(['padstart', () => 'THROW ' + (e && e.message)]); }
function c_replace_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s.replace('zz','y'); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['replace_nomatch', c_replace_nomatch()]); } catch (e) { R.push(['replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_join1() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=[s].join(''); t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['join1', c_join1()]); } catch (e) { R.push(['join1', () => 'THROW ' + (e && e.message)]); }
function c_plus_empty() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let t=s+''; t+='Y'; const h=0;
  s += "X";
  return () => (s);
}
try { R.push(['plus_empty', c_plus_empty()]); } catch (e) { R.push(['plus_empty', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
