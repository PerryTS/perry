// Temporal reached only through computed keys and unknown values: the
// whole-program facts cannot prove it unreached, so it stays linked and
// installed (R-TOP-HOLDS keeps a family live whenever unknown code may hold
// a Date, the global object or a computed member of either).
const parts = ["to", "Temporal", "Instant"];
const k = parts.join("");
const d: any = new Date(Date.UTC(2020, 0, 2, 3, 4, 5, 6));
console.log(String(d[k]()));

const g = "Tem" + "poral";
const T: any = (globalThis as any)[g];
console.log(typeof T, typeof T.Instant, typeof T.PlainDate);
console.log(String(T.Instant.fromEpochMilliseconds(86400000)));
console.log(String(T.PlainDate.from("2024-02-29").add({ days: 1 })));

const fns: any[] = [(x: any) => typeof x, (x: any) => x[k]()];
const f: any = fns[Number(JSON.parse("1"))];
console.log(String(f(new Date(0))));
