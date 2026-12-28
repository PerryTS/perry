// Loops, switches and nested finally blocks around return() and throw() at every suspension.
function* a(): any { for (;;) { try { yield 0; } finally { try { yield 1; } finally { yield 2; } break; } } yield 'after'; }
function* b(): any { for (;;) { try { try { yield 1; } finally { try { yield 2; } finally { yield 3; } } } finally { break; } } yield 'after'; }
function* c(): any { L: for (const x of [1, 2]) { for (const y of [3, 4]) { try { try { yield x + y; } finally { yield 'f'; } } finally { continue L; } } } yield 'after'; }
function* d(): any { while (true) { try { try { yield 1; } finally { yield 2; } } finally { if (true) break; } } yield 'after'; }
function* e(): any { do { try { try { yield 1; } finally { yield 2; } } finally { break; } } while (true); return 'r'; }
function* f(): any { switch (1) { case 1: try { try { yield 1; } finally { yield 2; } } finally { break; } } yield 'after'; }
function* g(): any { for (;;) { try { try { return 'x'; } finally { yield 2; } } finally { break; } } yield 'after'; }
function* h(): any { for (;;) { try { try { throw 'x'; } finally { yield 2; } } finally { break; } } yield 'after'; }
function* i(): any { for (;;) { try { try { yield 1; } finally { yield 2; } } finally { yield 3; break; } } yield 'after'; }
function* j(): any { for (;;) { try { try { try { yield 1; } finally { yield 2; } } finally { yield 3; } } finally { break; } } yield 'after'; }
function* k(): any { try { for (;;) { try { try { yield 1; } finally { yield 2; } } finally { break; } } yield 'mid'; } finally { yield 'z'; } }
for (const G of [a, b, c, d, e, f, g, h, i, j, k]) for (const op of ['return', 'throw']) for (const n of [1, 2, 3, 4]) { const it: any = G(); const out: any[] = []; try { for (let q = 0; q < n; q++) out.push(it.next().value); out.push(it[op]('X')); for (let q = 0; q < 5; q++) out.push(it.next()); } catch (e) { out.push('threw', e); } console.log(G.name, op, n, JSON.stringify(out)); }
