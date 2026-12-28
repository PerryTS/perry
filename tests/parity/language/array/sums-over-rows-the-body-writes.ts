// The rows of a captured array, summed while the body writes into them: a read
// sees the value the row holds by then, whatever it is.
function poke(row: any, j: number, v: any) { if (j === 3) row[4] = v; }
type Loop = (m: any, v: any) => () => any;
const loops: [string, Loop][] = [
  ["add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; poke(row, j, v); }
      }
      return s;
    };
  }],
  ["subtract", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s -= row[j]; poke(row, j, v); }
      }
      return s;
    };
  }],
  ["add | 0", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s = (s + row[j]) | 0; poke(row, j, v); }
      }
      return s;
    };
  }],
  ["xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; poke(row, j, v); }
      }
      return s;
    };
  }],
  ["or", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s = row[j] | s; poke(row, j, v); }
      }
      return s;
    };
  }],
  ["product", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j] * 2; poke(row, j, v); }
      }
      return s;
    };
  }],
  ["less", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { if (row[j] < 5) s++; poke(row, j, v); }
      }
      return s;
    };
  }],
  ["add, nothing written", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) s += row[j];
      }
      return s;
    };
  }],
  ["add | 0, nothing written", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) s = (s + row[j]) | 0;
      }
      return s;
    };
  }],
  ["xor, nothing written", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) s ^= row[j];
      }
      return s;
    };
  }],
];
const values: [string, any][] = [
  ["a bigint", 5n], ["a string", "7"], ["an object", { valueOf: () => 9 }],
  ["undefined", undefined], ["a fraction", 2.5], ["past int32", 4294967301],
];
for (const [name, loop] of loops)
  for (const [kind, v] of values) {
    const rows = JSON.parse("[[1,2,3,4,5,6,7,8],[8,7,6,5,4,3,2,1.5]]");
    let shown: string;
    try { const x = loop(rows, v)(); shown = `${typeof x} ${String(x)}`; }
    catch (e) { shown = (e as Error).name; }
    console.log(`${name}, ${kind}: ${shown}`);
  }
