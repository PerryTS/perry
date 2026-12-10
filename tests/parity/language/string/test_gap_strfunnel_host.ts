// @ts-nocheck
// A sole-owned string grown in place by += must not be seen grown through a name taken before the append
// (holders in family host: each case stores s, appends "X", then reads it back through the holder).
import { EventEmitter as __E } from 'events';
import { AsyncLocalStorage as __ALS } from 'async_hooks';
const N = 5 + (process.argv.length > 99 ? 1 : 0);
const R = [];
function c_settimeout() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  let v; const h=new Promise(r=>setTimeout((x)=>r(x),0,s));
  s += "X";
  return () => (h);
}
try { R.push(['settimeout', c_settimeout()]); } catch (e) { R.push(['settimeout', () => 'THROW ' + (e && e.message)]); }
function c_setimmediate() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Promise(r=>setImmediate((x)=>r(x),s));
  s += "X";
  return () => (h);
}
try { R.push(['setimmediate', c_setimmediate()]); } catch (e) { R.push(['setimmediate', () => 'THROW ' + (e && e.message)]); }
function c_nexttick() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=new Promise(r=>process.nextTick((x)=>r(x),s));
  s += "X";
  return () => (h);
}
try { R.push(['nexttick', c_nexttick()]); } catch (e) { R.push(['nexttick', () => 'THROW ' + (e && e.message)]); }
function c_queuemicro() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const t=s; const h=new Promise(r=>queueMicrotask(()=>r(t)));
  s += "X";
  return () => (h);
}
try { R.push(['queuemicro', c_queuemicro()]); } catch (e) { R.push(['queuemicro', () => 'THROW ' + (e && e.message)]); }
function c_emitter() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const E=__E; const e=new E(); const h=new Promise(r=>e.on('x',r)); e.emit('x',s);
  s += "X";
  return () => (h);
}
try { R.push(['emitter', c_emitter()]); } catch (e) { R.push(['emitter', () => 'THROW ' + (e && e.message)]); }
function c_emitter_once_later() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const E=__E; const e=new E(); const h=E.once(e,'x').then(a=>a[0]); e.emit('x',s);
  s += "X";
  return () => (h);
}
try { R.push(['emitter_once_later', c_emitter_once_later()]); } catch (e) { R.push(['emitter_once_later', () => 'THROW ' + (e && e.message)]); }
function c_als_run() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const {AsyncLocalStorage}={ AsyncLocalStorage: __ALS }; const als=new AsyncLocalStorage(); let g; als.run(s,()=>{ g=()=>als.getStore() }); const h=0;
  s += "X";
  return () => (g());
}
try { R.push(['als_run', c_als_run()]); } catch (e) { R.push(['als_run', () => 'THROW ' + (e && e.message)]); }
function c_als_enter() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const {AsyncLocalStorage}={ AsyncLocalStorage: __ALS }; const als=new AsyncLocalStorage(); als.enterWith(s); const h=0;
  s += "X";
  return () => (als.getStore());
}
try { R.push(['als_enter', c_als_enter()]); } catch (e) { R.push(['als_enter', () => 'THROW ' + (e && e.message)]); }
function c_msgchannel() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const mc=new MessageChannel(); const h=new Promise(r=>{mc.port2.onmessage=(e)=>{r(e.data); mc.port1.close(); mc.port2.close();}}); mc.port1.postMessage(s);
  s += "X";
  return () => (h);
}
try { R.push(['msgchannel', c_msgchannel()]); } catch (e) { R.push(['msgchannel', () => 'THROW ' + (e && e.message)]); }
function c_abort_reason() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const ac=new AbortController(); ac.abort(s); const h=ac.signal;
  s += "X";
  return () => (h.reason);
}
try { R.push(['abort_reason', c_abort_reason()]); } catch (e) { R.push(['abort_reason', () => 'THROW ' + (e && e.message)]); }
function c_event_target() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const et=new EventTarget(); let v; et.addEventListener('x',e=>{v=e.detail}); et.dispatchEvent(new CustomEvent('x',{detail:s})); const h=0;
  s += "X";
  return () => (v);
}
try { R.push(['event_target', c_event_target()]); } catch (e) { R.push(['event_target', () => 'THROW ' + (e && e.message)]); }
function c_process_env() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  process.env.SF_T=s; const h=0;
  s += "X";
  return () => (process.env.SF_T);
}
try { R.push(['process_env', c_process_env()]); } catch (e) { R.push(['process_env', () => 'THROW ' + (e && e.message)]); }
function c_console_count() {
  let s = "";
  for (let i = 0; i < N; i++) s += "ab";
  const h=0;
  s += "X";
  return () => ('ok');
}
try { R.push(['console_count', c_console_count()]); } catch (e) { R.push(['console_count', () => 'THROW ' + (e && e.message)]); }
(async () => {
  for (const [n, f] of R) {
    let v; try { v = await f(); } catch (e) { v = 'REJ ' + (e && e.message !== undefined ? e.message : e); }
    console.log(n + ': ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  }
})();
