import dflt, { count, flow, expr, renamed, who, boom } from './fixtures/argc_mod/lib.mjs'; import * as ns from './fixtures/argc_mod/lib.mjs';
const xs = [1, 2, 3], op = (x) => [x][Math.random() > 2 ? 1 : 0], log = (...a) => console.log(...a);
log(count(), count(1), count(1, 2, 3), count(...xs), count.call(null, 1), count.apply(null, xs), op(count)(1, 2), count.bind(null, 1)(2));
log(ns.count(), ns['cou' + 'nt'](...xs), op(ns).count(1), ns.default(1), ns.who.call({}, 1, 2));
log(flow((x) => x + 1)(1), flow((x) => x + 1, (x) => x * 2)(1), flow((x, y) => x + y, (x) => x * 2, (x) => -x)(1, 2), op(flow)((x) => x, (x) => [x])(5));
log(expr(), expr(1, 2), expr(...xs), op(expr)(1), renamed(1, 2), renamed(...xs), op(renamed)(), dflt(), dflt(1, 2), op(dflt)(1), who(), who(1), op(who)(1, 2), who.call({}, 1), xs.map(count));
const t = { v: 0 }; let s = 0; for (let i = 0; i < 30000; i++) { const r = count({ toString() { return 'k' + i; } }, { v: i }); s += r.length; } log(s);
for (const f of [() => boom(1), () => op(boom)(1, 2), () => ns.boom(...xs)]) try { f(); } catch (e) { log(e.message, (e.stack.match(/at (\w+\.)?boom/g) || []).length); }
