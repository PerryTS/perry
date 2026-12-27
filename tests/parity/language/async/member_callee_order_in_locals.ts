// The callee read of a call on a local object comes before a suspending argument.
async function a1() { const ns: any = { mid: { inner: { f(x: any) { return 'old'; } } } }; const r = ns.mid.inner.f(await Promise.resolve().then(() => { ns.mid.inner.f = () => 'new'; })); return r; }
async function a2() { const ns: any = { mid: { inner: { f(x: any) { return 'old'; } } } }; return ns.mid.inner.f(await Promise.resolve().then(() => { ns.mid.inner.f = () => 'new'; })); }
async function a3() { const ns: any = { mid: { inner: { f(x: any) { return 'old'; } } } }; console.log(ns.mid.inner.f(await Promise.resolve().then(() => { ns.mid.inner.f = () => 'new'; }))); }
async function a4() { const ns: any = { mid: { inner: { f(x: any) { return 'old'; } } } }; const p = Promise.resolve().then(() => { ns.mid.inner = { f() { return 'other'; } }; }); return [ns.mid.inner.f(await p)]; }
function* a5(): any { const ns: any = { f(x: any) { return 'old'; } }; const r = ns.f(yield () => { ns.f = () => 'new'; }); return r; }
(async () => { console.log(await a1(), await a2()); await a3(); console.log(await a4()); const it = a5(); it.next().value(); console.log(it.next().value); })();
