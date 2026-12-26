import { Writable } from 'node:stream';
const t = () => new Promise((r) => setTimeout(r, 10));
{ const w = new Writable({ write(c, e, cb) { setTimeout(cb, 2); }, destroy(e, cb) { console.log('_destroy', e); cb(e); } }); console.log(w.writable); w.write('a'); w.end(); w.on('finish', () => console.log('finish')); w.on('close', () => console.log('close')); await t(); console.log(w.writable, w.destroyed); }
{ const w = new Writable({ write(c, e, cb) { setTimeout(cb, 2); } }); w.on('error', () => {}); w.destroy(); console.log(w.writable, w.destroyed); }
{ const w = new Writable({ write(c, e, cb) { setTimeout(cb, 2); } }); w.write('', () => console.log('empty')); w.end(() => console.log('e1')); w.end(() => console.log('e2')); await t(); w.end((e: any) => console.log('e3', e?.code)); await t(); }
{ const w = new Writable({ write(c, e, cb) { setTimeout(() => cb(new Error('x')), 2); } }); w.on('error', (e) => console.log('error', e.message)); for (const n of 'abc') w.write(n, (e: any) => console.log(n, e?.code ?? e?.message)); w.destroy(); await t(); }
