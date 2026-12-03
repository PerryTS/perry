function choose(a, b, c) { return c; }
const make = choose.bind(null, ...[]);
try { make().marker(); } catch (e) { console.log(e.name); }
