// `o.m()` of an async function expression stored on a prototype object runs to
// its first `await` before the call returns, and keeps `this` after it.
function P(n) { this.n = n; }
P.prototype.now = async function (a) { return this.n + a };
P.prototype.later = async function (a, b = 1) { const k = await this.now(a); await null; return k + this.n + b };
P.prototype.bad = async function () { throw new Error('no' + this.n) };
P.prototype.start = async function (l) { l.push('in' + this.n); await null; l.push('out' + this.n) };
P.prototype.arrow = async (x) => { await null; return x * 2 };
const log = [];
const p = new P(5);
const done = p.start(log);
log.push('after');
done.then(async () => {
  console.log(log.join(), await p.now(1), await p.later(2), await p.later(2, 3), await p.arrow(4));
  console.log(await p.bad().catch((e) => e.message), p.now(1) instanceof Promise);
});
