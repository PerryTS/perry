// R-TOINT-USES: a cell that may hold `undefined` (a read past the end) and
// whose every use is a ToInt32 (`>>`, `>>>`, `|`) or a compare with a
// nonzero literal stores as its ToInt32. Three negative controls keep their
// cells: an `=== undefined` use, a `== 0` use and a `+ 1` use.
function run(arr: Uint8Array) {
  let d = 0, u = 0, z = 0, p = 0;
  const load = (k: number) => {
    d = arr[k];
    u = arr[k];
    z = arr[k];
    p = arr[k];
  };
  let acc = 0;
  for (let k = 0; k < arr.length + 3; k++) {
    load(k);
    acc = (acc * 7 + (d >> 1) + (d >>> 7) + ((d << 8) | 1)) | 0;
    if (d == 0xff) acc ^= 0x55;
  }
  load(arr.length + 5);
  console.log("toint", acc, d >> 0, d >>> 7, (d << 8) | 3);
  console.log("undef", u === undefined, String(u));
  console.log("zero", z == 0, z == null);
  console.log("plus", p + 1);
}
const arr = new Uint8Array([1, 2, 0xff, 128, 0, 77]);
run(arr);
