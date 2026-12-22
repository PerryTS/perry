// An element store whose receiver may be a Uint8ClampedArray or null: the
// holder field starts null, so the store sites see both. A store (and an
// update) on null throws the TypeError of [[Set]] / [[Get]]; on the array it
// converts per kind (ToUint8Clamp).
interface Holder {
  data: Uint8ClampedArray | null;
}
function put(data: Uint8ClampedArray, k: number, v: number): void {
  data[k] = v;
  data[k + 1] = v * 2;
}
function bump(data: Uint8ClampedArray, k: number): void {
  data[k] += 1;
}
const h: Holder = { data: null };
const tries: Array<() => void> = [
  () => put(h.data as Uint8ClampedArray, 0, 1),
  () => bump(h.data as Uint8ClampedArray, 0),
];
for (const f of tries) {
  try {
    f();
    console.log("no throw");
  } catch (e) {
    console.log(e instanceof TypeError, (e as Error).message);
  }
}
h.data = new Uint8ClampedArray(8);
put(h.data, 0, 200);
bump(h.data, 2);
put(h.data, 4, 1.5);
put(h.data, 6, -3);
bump(h.data, 1);
console.log(Array.from(h.data).join(","));
