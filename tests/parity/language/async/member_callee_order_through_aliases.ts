// Module objects whose methods and receivers a suspended argument replaces.
class S { static f(x: any) { return ['S', x]; } g(x: any) { return ['g', x]; } }
const ns: any = { mid: { inner: { f(x: any) { return ['old', x]; } } } };
const swap = () => Promise.resolve().then(() => { ns.mid.inner.f = (x: any) => ['new', x]; ns.mid.inner = { f: (x: any) => ['other', x] }; return 1; });
const reset = () => { ns.mid = { inner: { f(x: any) { return ['old', x]; } } }; };
async function t1() { return ns.mid?.inner?.f(await swap()); }
async function t2() { const al = ns.mid.inner; return al.f(await swap()); }
async function t3() { const { inner } = ns.mid; return inner.f(await swap()); }
async function t4() { return ns.mid.inner.f(await swap()); }
const lit = { mid: { inner: { f(x: any) { return ['old', x]; } } } };
const swapL = () => Promise.resolve().then(() => { (lit.mid.inner as any).f = (x: any) => ['new', x]; return 1; });
const resetL = () => { lit.mid.inner.f = (x: any) => ['old', x]; };
async function l1() { return lit.mid?.inner?.f(await swapL()); }
async function l2() { const al = lit.mid.inner; return al.f(await swapL()); }
async function l3() { const { inner } = lit.mid; return inner.f(await swapL()); }
async function l4() { return lit.mid.inner.f(await swapL()); }
async function main() { for (const t of [t1, t2, t3, t4]) { reset(); console.log(t.name, await t()); } for (const t of [l1, l2, l3, l4]) { resetL(); console.log(t.name, await t()); } }
main();
