lab: { var one = { v: 1 }; break lab }
if (one) { var two = { v: 2 }; }
for (var i = 0, last = {}; i < 3; i++) last.v = i;
try { var three = { v: 3 } } catch (e) {}
switch (1) { case 1: var four = { v: 4 } }
{ function five() { return one.v + 4 } }
class K { static make() { return [one.v, two.v, i, last.v, three.v, four.v, five()].join() } }
module.exports = K;
