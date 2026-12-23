// What each kind of parameter stores. A string of up to five bytes is inline
// in Perry's value word, and must bind like any other.
import Database from "better-sqlite3";

const db = new Database(":memory:");
db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, v)");
const insert = db.prepare("INSERT INTO t VALUES (?, ?)");
const seen = db.prepare("SELECT typeof(v) AS type, quote(v) AS text FROM t WHERE id = ?");
let id = 0;
const show = (label: string, value: any) => {
  id += 1;
  insert.run(id, value);
  console.log(label, JSON.stringify(seen.get(id)));
};

const made = String.fromCharCode(111, 107);
for (const text of ["", "x", "ab", "abcde", "abcdef", "台", "台北", made, "a longer text"])
  show(`string ${JSON.stringify(text)}`, text);
show("null", null);
show("undefined", undefined);
show("fraction", 1.5);
show("bigint", 5n);
show("smallest bigint", -9223372036854775808n);
show("largest bigint", 9223372036854775807n);
show("Buffer", Buffer.from("ab"));
show("empty Buffer", Buffer.alloc(0));
show("Uint8Array", new Uint8Array([1, 255]));
try {
  insert.run(99, 9223372036854775808n);
  console.log("bound");
} catch (error: any) {
  console.log(error.name, error.message);
}

// The same values in WHERE, through each reading method.
const byText = db.prepare("SELECT count(*) AS n FROM t WHERE v = ?");
for (const text of ["x", "abcde", "abcdef", made])
  console.log(`where ${text}`, JSON.stringify(byText.get(text)), JSON.stringify(byText.all(text)));
const erased: any = byText;
console.log("untyped receiver", JSON.stringify(erased.get("ab")));

const pair = db.prepare("SELECT ? AS a, ? AS b, ? AS c");
console.log(JSON.stringify(pair.get("no", "yes", "maybe not")));
db.close();
