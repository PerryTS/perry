// `stmt.iterate()` steps the statement once per `next()`, as node does: the
// iterator sees writes made while it is open, holds the statement until it
// ends, and `return()` resets it.
import { DatabaseSync } from 'node:sqlite';

const t = (name: string, f: () => unknown) => {
  try {
    console.log(name, JSON.stringify(f(), (_k, v) => (typeof v === 'bigint' ? `${v}n` : v)));
  } catch (e: any) {
    console.log(name, 'THROW', e.code, e.errcode ?? '', e.message);
  }
};
const n = (it: any) => {
  const r = it.next();
  return r.done ? 'done' : r.value;
};
let hook: (x: number) => void = () => {};
const once = (f: () => void) => {
  hook = () => {
    hook = () => {};
    f();
  };
};
const mk = () => {
  const db = new DatabaseSync(':memory:');
  db.exec("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT); INSERT INTO t VALUES (1,'[1]'),(2,'[2]'),(3,'[3]'),(4,'[4]')");
  db.function('h', (x: any) => {
    hook(x);
    return x;
  });
  return db;
};

let db = mk();
let q = db.prepare('SELECT * FROM t');

// only the rows asked for are stepped
db.exec('CREATE TABLE big(x); INSERT INTO big WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM c WHERE i<5000) SELECT i FROM c');
const big = db.prepare('SELECT x FROM big');
for (const r of big.iterate()) break;
t('one row costs few steps', () => big.stat('vmStep') < 100);
const [first] = big.iterate() as any;
t('destructured', () => [first, big.stat('vmStep') < 100]);

// writes while the iterator is open
let it: any = q.iterate();
t('first', () => n(it));
db.exec("INSERT INTO t VALUES (5,'[5]'); UPDATE t SET v='[20]' WHERE id=2; DELETE FROM t WHERE id=3");
t('after writes', () => [n(it), n(it), n(it), n(it), n(it)]);
t('after done', () => [it.next(), it.next(), it.return()]);

// running the statement again invalidates
for (const m of ['run', 'get', 'all', 'iterate'] as const) {
  it = q.iterate();
  n(it);
  t(`invalidated by ${m}`, () => {
    (q as any)[m]();
    return n(it);
  });
  t('again', () => n(it));
  t('return', () => it.return());
  t('after return', () => n(it));
}
it = q.iterate();
const it2 = q.iterate();
t('two: newer', () => [n(it2), n(it2)]);
t('two: older', () => n(it));
t('two: older return resets', () => [it.return(), n(it2)]);

const old = q.iterate();
while (n(old) !== 'done');
const newer = q.iterate();
t('return after done leaves the newer', () => [n(newer), old.return(), n(newer)]);

const q2 = db.prepare('SELECT id FROM t ORDER BY id DESC');
const a = q.iterate();
const b = q2.iterate();
t('interleaved', () => [n(a), n(b), n(a), n(b)]);

// leaving the loop, then reuse
for (const r of q.iterate()) break;
t('after break', () => q.all().length);
try {
  for (const r of q.iterate()) throw new Error('x');
} catch {}
t('after throw', () => q.all().length);
it = q.iterate();
t('return unadvanced', () => [it.return(), it.next()]);

// flags apply to the rows not yet read
it = q.iterate();
n(it);
q.setReadBigInts(true);
t('bigints', () => n(it));
q.setReadBigInts(false);
q.setReturnArrays(true);
t('arrays', () => n(it));
q.setReturnArrays(false);

// abandoned half way, no return()
it = q.iterate();
n(it);
t('abandoned: write', () => db.exec("INSERT INTO t VALUES (9,'[9]')"));
t('abandoned: transaction', () => db.exec("BEGIN; INSERT INTO t VALUES (10,'[10]'); COMMIT"));
t('abandoned: drop', () => db.exec('DROP TABLE t'));
t('abandoned: vacuum', () => db.exec('VACUUM'));
t('abandoned: run again', () => q.all().length);
it = q.iterate();
n(it);
t('abandoned: close', () => db.close());
t('closed: next', () => n(it));
t('closed: return', () => it.return());
db.open();
t('reopened: next', () => n(it));

for (const how of ['close', 'dispose']) {
  db = mk();
  q = db.prepare('SELECT * FROM t');
  it = q.iterate();
  n(it);
  t(`statement ${how}`, () => (how === 'close' ? q.close() : q[Symbol.dispose]()));
  t('next', () => n(it));
  t('return', () => it.return());
  t('table is free', () => db.exec('DROP TABLE t'));
}
db = mk();
q = db.prepare('SELECT * FROM t');
it = q.iterate();
while (n(it) !== 'done');
q.all();
t('done, rerun', () => n(it));
db.close();
t('done, closed', () => n(it));

// errors in the middle
db = mk();
db.exec("UPDATE t SET v='bad' WHERE id=3");
q = db.prepare('SELECT id, json(v) j FROM t');
it = q.iterate();
for (let i = 0; i < 6; i++) t('step error', () => n(it));
db.exec('CREATE TABLE b(x INTEGER); INSERT INTO b VALUES (1),(9007199254740993),(3)');
it = db.prepare('SELECT x FROM b').iterate();
for (let i = 0; i < 4; i++) t('range error', () => n(it));

// bind errors come from iterate() and invalidate
q = db.prepare('SELECT id FROM t WHERE id >= ?');
t('bind count', () => typeof q.iterate(1, 2));
t('bind type', () => typeof q.iterate(Symbol()));
it = q.iterate(1);
n(it);
t('failed all', () => q.all(1, 2));
t('next', () => n(it));

// DML runs at the first next(), not at iterate()
db.exec('CREATE TABLE d(x)');
const count = () => (db.prepare('SELECT count(*) c FROM d').get() as any).c;
it = db.prepare('INSERT INTO d VALUES (1),(2),(3) RETURNING x').iterate();
t('unadvanced', count);
t('row', () => [n(it), count()]);
t('returned', () => [it.return(), count()]);
it = db.prepare('INSERT INTO d VALUES (4)').iterate();
t('no rows', () => [count(), it.next(), count(), it.next(), count()]);
it = db.prepare('INSERT INTO d VALUES (5),(6) RETURNING x').iterate();
n(it);
t('pending write: begin', () => db.exec('BEGIN'));
t('pending write: commit', () => db.exec('COMMIT'));
t('pending write: rest', () => [n(it), n(it), count()]);

// re-entry from a user function
db = mk();
q = db.prepare('SELECT h(id) id FROM t');
it = q.iterate();
once(() => t('inner next', () => n(it)));
t('outer', () => n(it));
once(() => t('inner return', () => it.return()));
t('outer', () => n(it));
once(() => {
  throw new Error('boom');
});
t('udf throws', () => n(it));
t('restarted', () => n(it));
once(() => t('statement close', () => q.close()));
t('outer', () => n(it));
t('rest', () => [n(it), n(it)]);

// allocation between rows
db = mk();
db.exec('CREATE TABLE w(id INTEGER PRIMARY KEY, s TEXT, b BLOB); INSERT INTO w WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM c WHERE i<3000) SELECT i, printf(\'%0200d\', i), zeroblob(100) FROM c');
let sum = 0;
let keep: any[] = [];
for (const r of db.prepare('SELECT * FROM w').iterate() as any) {
  const junk = Array.from({ length: 200 }, (_, i) => ({ i, s: r.s + i }));
  sum += Number(r.s) + junk.length + r.b.length;
  if (r.id % 500 === 0) keep.push(r);
}
t('sum', () => [sum, keep.map((r) => r.id + r.s.slice(-4))]);
for (let i = 0; i < 2000; i++) db.prepare('SELECT * FROM w').iterate().next();
t('dropped iterators', () => db.prepare('SELECT count(*) c FROM w').get());

// deserialize with an iterator open must not crash (node finalizes the
// statement; only survival is compared)
it = db.prepare('SELECT * FROM w').iterate();
it.next();
try {
  db.deserialize(db.serialize());
} catch {}
t('survived deserialize', () => 1);
