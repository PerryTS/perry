const base = 1;
module.exports = { early: run(3), run };
if (base) return;
function* gen(n) { for (let i = 0; i < n; i++) yield i + base; }
function run(n) { return [...gen(n)].join(); }
