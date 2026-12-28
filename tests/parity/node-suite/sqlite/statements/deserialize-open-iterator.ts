// `deserialize()` replaces the database even when an iterator of it was left
// open part way, and ends that iterator.
import { DatabaseSync } from 'node:sqlite';

const source = new DatabaseSync(':memory:');
source.exec('CREATE TABLE t(id INTEGER PRIMARY KEY); INSERT INTO t VALUES (1),(2),(3),(4),(5)');
const image = source.serialize();

function t(name: string, fn: () => unknown) {
  try {
    console.log(name, JSON.stringify(fn()));
  } catch (e: any) {
    console.log(name, 'threw', e.code, e.message);
  }
}
function open() {
  const db = new DatabaseSync(':memory:');
  db.exec('CREATE TABLE t(id INTEGER PRIMARY KEY); INSERT INTO t VALUES (1),(2),(3)');
  return db;
}
const count = (db: DatabaseSync) => db.prepare('SELECT count(*) c FROM t').get();

{
  const db = open();
  const a = db.prepare('SELECT id FROM t').iterate();
  const b = db.prepare('SELECT id FROM t').iterate();
  const unstarted = db.prepare('SELECT id FROM t').iterate();
  t('first', () => [a.next(), b.next()]);
  t('deserialize', () => db.deserialize(image));
  t('old iterator', () => a.next());
  t('unstarted iterator', () => unstarted.next());
  t('rows', () => count(db));
  t('close', () => db.close());
}

// The aggregate of the open row finishes while the statement is reset. Its
// callback may not deserialize again.
{
  const db = open();
  let nested = '';
  db.aggregate('total', {
    start: 0,
    step: (sum: number, id: number) => sum + id,
    result: (sum: number) => {
      try {
        db.deserialize(image);
      } catch (e: any) {
        nested = e.message;
      }
      return sum;
    },
  });
  const it = db.prepare('SELECT id, total(id) s FROM t GROUP BY id').iterate();
  t('aggregate', () => it.next());
  t('deserialize over aggregate', () => db.deserialize(image));
  t('nested', () => nested);
  t('rows', () => count(db));
}

{
  const db = open();
  db.function('replace_db', (id: number) => {
    db.deserialize(image);
    return id;
  });
  t('in a callback', () => db.prepare('SELECT replace_db(id) FROM t').all());
  t('rows', () => count(db));
}
