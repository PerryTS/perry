// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family ident: each case stores s, appends "X", then reads it back through the holder).
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_tostring() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.toString(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['tostring', c_tostring()]); } catch (e) { R.push(['tostring', () => 'THROW ' + (e && e.message)]); }
function c_valueof() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.valueOf(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['valueof', c_valueof()]); } catch (e) { R.push(['valueof', () => 'THROW ' + (e && e.message)]); }
function c_String() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=String(s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['String', c_String()]); } catch (e) { R.push(['String', () => 'THROW ' + (e && e.message)]); }
function c_template() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=`${s}`; h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['template', c_template()]); } catch (e) { R.push(['template', () => 'THROW ' + (e && e.message)]); }
function c_concat0() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.concat(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['concat0', c_concat0()]); } catch (e) { R.push(['concat0', () => 'THROW ' + (e && e.message)]); }
function c_concat_empty() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.concat(''); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['concat_empty', c_concat_empty()]); } catch (e) { R.push(['concat_empty', () => 'THROW ' + (e && e.message)]); }
function c_slice0() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.slice(0); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['slice0', c_slice0()]); } catch (e) { R.push(['slice0', () => 'THROW ' + (e && e.message)]); }
function c_substring0() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.substring(0); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['substring0', c_substring0()]); } catch (e) { R.push(['substring0', () => 'THROW ' + (e && e.message)]); }
function c_substr0() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.substr(0); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['substr0', c_substr0()]); } catch (e) { R.push(['substr0', () => 'THROW ' + (e && e.message)]); }
function c_lower() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.toLowerCase(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['lower', c_lower()]); } catch (e) { R.push(['lower', () => 'THROW ' + (e && e.message)]); }
function c_upper_noop() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.toUpperCase().toLowerCase(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['upper_noop', c_upper_noop()]); } catch (e) { R.push(['upper_noop', () => 'THROW ' + (e && e.message)]); }
function c_normalize() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.normalize(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['normalize', c_normalize()]); } catch (e) { R.push(['normalize', () => 'THROW ' + (e && e.message)]); }
function c_trim() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.trim(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['trim', c_trim()]); } catch (e) { R.push(['trim', () => 'THROW ' + (e && e.message)]); }
function c_padstart() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.padStart(1); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['padstart', c_padstart()]); } catch (e) { R.push(['padstart', () => 'THROW ' + (e && e.message)]); }
function c_padend() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.padEnd(1); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['padend', c_padend()]); } catch (e) { R.push(['padend', () => 'THROW ' + (e && e.message)]); }
function c_repeat1() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.repeat(1); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['repeat1', c_repeat1()]); } catch (e) { R.push(['repeat1', () => 'THROW ' + (e && e.message)]); }
function c_replace_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.replace('zz','y'); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['replace_nomatch', c_replace_nomatch()]); } catch (e) { R.push(['replace_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_replaceall_nomatch() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.replaceAll('zz','y'); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['replaceall_nomatch', c_replaceall_nomatch()]); } catch (e) { R.push(['replaceall_nomatch', () => 'THROW ' + (e && e.message)]); }
function c_join1() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[s].join(''); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['join1', c_join1()]); } catch (e) { R.push(['join1', () => 'THROW ' + (e && e.message)]); }
function c_wellformed() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.toWellFormed(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['wellformed', c_wellformed()]); } catch (e) { R.push(['wellformed', () => 'THROW ' + (e && e.message)]); }
function c_plus_empty() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s+''; h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['plus_empty', c_plus_empty()]); } catch (e) { R.push(['plus_empty', () => 'THROW ' + (e && e.message)]); }
function c_empty_plus() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=''+s; h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['empty_plus', c_empty_plus()]); } catch (e) { R.push(['empty_plus', () => 'THROW ' + (e && e.message)]); }
function c_at_str() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=String.prototype.concat.call(s); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['at_str', c_at_str()]); } catch (e) { R.push(['at_str', () => 'THROW ' + (e && e.message)]); }
function c_trimstart() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.trimStart(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['trimstart', c_trimstart()]); } catch (e) { R.push(['trimstart', () => 'THROW ' + (e && e.message)]); }
function c_trimend() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.trimEnd(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['trimend', c_trimend()]); } catch (e) { R.push(['trimend', () => 'THROW ' + (e && e.message)]); }
function c_localelower() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=s.toLocaleLowerCase(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['localelower', c_localelower()]); } catch (e) { R.push(['localelower', () => 'THROW ' + (e && e.message)]); }
function c_json_rt() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=JSON.parse(JSON.stringify(s)); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['json_rt', c_json_rt()]); } catch (e) { R.push(['json_rt', () => 'THROW ' + (e && e.message)]); }
function c_array_join_map() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h={t:null}; let t=[s].map(x=>x).join(); h.t=()=>t;
  s += "X";
  return () => (h.t());
}
try { R.push(['array_join_map', c_array_join_map()]); } catch (e) { R.push(['array_join_map', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
