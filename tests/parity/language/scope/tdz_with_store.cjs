// A store inside `with` that the object does not take reaches the binding: a
// ReferenceError before its declaration has run, a TypeError on a `const` after.
// Only names are printed: V8 words this ReferenceError "y is not defined".
function t(name, f) { let r; try { r = f(); } catch (e) { r = e.name; } console.log(name, JSON.stringify(r)); }
t('const early', () => { const h = function () { with ({}) { y = 1; } }; h(); const y = 0; return y; });
t('const late', () => { const h = function () { with ({}) { y = 1; } }; const y = 0; h(); return y; });
t('const both', () => { const out = []; const h = function () { with ({}) { y = 1; } }; try { h(); } catch (e) { out.push(e.name); } const y = 0; try { h(); } catch (e) { out.push(e.name); } out.push(y); return out; });
t('const taken by the object', () => { const o = { y: 0 }; const h = function () { with (o) { y = 1; } }; h(); const y = 5; return [o.y, y]; });
t('let early', () => { const h = function () { with ({}) { y = 1; } }; h(); let y = 0; return y; });
t('let late', () => { const h = function () { with ({}) { y = { a: [1] }; } }; let y = 0; h(); return y; });
t('let taken by the object', () => { const o = { y: 0 }; const h = function () { with (o) { y = 1; } }; h(); let y = 5; h(); return [o.y, y]; });
t('value first', () => { const out = []; const h = function () { with ({}) { y = out.push('value'); } }; try { h(); } catch (e) { out.push(e.name); } const y = 0; return out; });
t('nested', () => { const h = function () { with ({}) { with ({ z: 1 }) { y = z; } } }; h(); const y = 0; return y; });
t('loop', () => { const out = []; for (let i = 0; i < 2; i++) { const h = function () { with ({}) { y = i; } }; try { h(); } catch (e) { out.push(e.name); } const y = i; try { h(); } catch (e) { out.push(e.name); } out.push(y); } return out; });
t('declared before', () => { const y = 0; with ({}) { y = 1; } return y; });
t('generator', () => { function* g() { for (let i = 0; i < 2; i++) { const h = function () { with ({}) { y = 1; } }; try { h(); } catch (e) { yield e.name; } yield i; const y = i; try { h(); } catch (e) { yield e.name; } yield y; } } return [...g()]; });
