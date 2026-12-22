// A `with` object and a direct eval see a name whose declaration comes later.
function t(name, f) { let r; try { r = f(); } catch (e) { r = e.name + ': ' + e.message; } console.log(name, typeof r === 'function' ? 'fn' : JSON.stringify(r)); }
t('eval-captured', () => { function f(source){ const native = () => x; if (false) x; const read = eval(source); let x = 7; return [native(), read()]; } return f("() => x"); });
t('eval-captured-store', () => { function f(s){ const native = () => x; if (false) x; const w = eval(s); let x = 7; w(9); return [native(), x]; } return f("(v) => { x = v }"); });
t('eval-dead-direct', () => { let x = 'outer'; { if (false) x; const r = eval('x'); let x = 1; return r; } });
t('with-hit', () => { const out = []; with ({x: 1}) { out.push(x) } let x = 2; return out; });
t('with-miss', () => { with ({y: 1}) { return x } let x = 2; });
t('with-member', () => { let r; with ({x: {p: 5}}) { r = x.p } let x = 2; return r; });
t('with-new', () => { let r; with ({X: class { q = 3 }}) { r = new X().q } class X {} return r; });
t('with-typeof', () => { let r; with ({x: 1}) { r = typeof x } let x = 2; return r; });
t('with-typeof-miss', () => { let r; with ({}) { r = typeof x } let x = 2; return r; });
t('with-store', () => { const o = {x: 1}; with (o) { x = 8 } let x = 2; return [o.x, x]; });
t('with-store-miss', () => { const o = {}; with (o) { x = 8 } let x = 2; return [o.x, x]; });
t('with-destruct', () => { const o = {x: 1}; with (o) { [x] = [4]; } let x = 2; return [o.x, x]; });
t('with-destruct-miss', () => { const o = {}; with (o) { [x] = [4]; } let x = 2; return [o.x, x]; });
t('with-obj', () => { let r; with ({x: {}}) { r = x } let x = 2; return r; });
t('with-inner-let', () => { with ({x: 1}) { const r = x; let x = 3; return r; } });
t('with-heritage', () => { let r; with ({B: class { b = 4 }}) { class C extends B {} r = new C().b } class B {} return r; });
t('with-heritage-miss', () => { with ({}) { class C extends B {} } class B {} return 1; });
t('with-fn-later', () => { let g; with ({x: 1}) { g = () => x } let x = 2; return g(); });
t('with-delete', () => { const o = {x: 1}; let r; with (o) { r = delete x } let x = 2; return [r, o]; });
t('with-tpl', () => { let r; with ({x: 1}) { r = `${x}` } let x = 2; return r; });
t('delete-miss', () => { let r = delete x; let x = 1; return r; });
t('global-store', () => { zz = 1; let zz; });
t('fn-in-block', () => { { const r = f(); function f() { return 5 } let q = 1; return r + q; } });
t('eval-in-dead', () => { x; eval('1'); let x = 1; });
