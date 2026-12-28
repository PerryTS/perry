// Two reads of the same element in one iteration, with a store into the row between
// them: the second read sees the stored value, whichever way the store is written.
const bytes = new Uint8Array(8);
function poke(row: any, j: number, v: any) { if (j === 3) row[4] = v; }
type Loop = (m: any, v: any) => () => any;
const loops: [string, Loop][] = [
  ["the same name, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; row[j] = v; s += row[j]; }
      }
      return s;
    };
  }],
  ["the same name, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; row[j] = v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["under an if, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; if (j === 4) row[j] = v; s += row[j]; }
      }
      return s;
    };
  }],
  ["under an if, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; if (j === 4) row[j] = v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["in a call, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; poke(row, j - 1, v); s += row[j]; }
      }
      return s;
    };
  }],
  ["in a call, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; poke(row, j - 1, v); s ^= row[j]; }
      }
      return s;
    };
  }],
  ["another name, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: any = row;
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; other[j] = v; s += row[j]; }
      }
      return s;
    };
  }],
  ["another name, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: any = row;
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; other[j] = v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["through the captured array, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; if (j === 4) rows[i][j] = v; s += row[j]; }
      }
      return s;
    };
  }],
  ["through the captured array, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; if (j === 4) rows[i][j] = v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a typed name under an if, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: number[] = row;
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; if (j === 4) other[j] = v; s += row[j]; }
      }
      return s;
    };
  }],
  ["a typed name under an if, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: number[] = row;
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; if (j === 4) other[j] = v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a compound store under an if, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: number[] = row;
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; if (j === 4) other[j] *= v; s += row[j]; }
      }
      return s;
    };
  }],
  ["a compound store under an if, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: number[] = row;
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; if (j === 4) other[j] *= v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["an update under an if, add", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; if (j === 4) row[j]++; s += row[j]; }
      }
      return s;
    };
  }],
  ["an update under an if, xor", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; if (j === 4) row[j]++; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["an inner loop, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; for (let q = j; q <= j; q++) row[q] = v; s += row[j]; }
      }
      return s;
    };
  }],
  ["an inner loop, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; for (let q = j; q <= j; q++) row[q] = v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a while loop, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; let w = 0; while (w < 1) { row[j] = v; w++; } s += row[j]; }
      }
      return s;
    };
  }],
  ["a while loop, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; let w = 0; while (w < 1) { row[j] = v; w++; } s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a switch, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; switch (j) { case 4: row[j] = v; } s += row[j]; }
      }
      return s;
    };
  }],
  ["a switch, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; switch (j) { case 4: row[j] = v; } s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a try, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; try { if (j === 4) row[j] = v; } finally { s += 0; } s += row[j]; }
      }
      return s;
    };
  }],
  ["a try, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; try { if (j === 4) row[j] = v; } finally { s += 0; } s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a conditional, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; j === 4 ? (row[j] = v) : 0; s += row[j]; }
      }
      return s;
    };
  }],
  ["a conditional, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; j === 4 ? (row[j] = v) : 0; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a logical and, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; j === 4 && (row[j] = v); s += row[j]; }
      }
      return s;
    };
  }],
  ["a logical and, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; j === 4 && (row[j] = v); s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a push and a pop, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: number[] = row;
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; if (j === 4) { other.pop(); other.push(v); } s += row[j]; }
      }
      return s;
    };
  }],
  ["a push and a pop, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        const other: number[] = row;
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; if (j === 4) { other.pop(); other.push(v); } s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a shorter length, add", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; if (j === 4) row.length = 4; s += row[j]; }
      }
      return s;
    };
  }],
  ["a shorter length, xor", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; if (j === 4) row.length = 4; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["a typed array beside it, add", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; bytes[j] = v; s += row[j]; }
      }
      return s;
    };
  }],
  ["a typed array beside it, xor", (m, v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; bytes[j] = v; s ^= row[j]; }
      }
      return s;
    };
  }],
  ["nothing written, add", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s += row[j]; s += row[j]; }
      }
      return s;
    };
  }],
  ["nothing written, xor", (m, _v) => {
    const rows = m;
    return () => {
      let s: any = 0;
      for (let i = 0, n = rows.length; i < n; i++) {
        const row = rows[i];
        for (let j = 0, k = row.length; j < k; j++) { s ^= row[j]; s ^= row[j]; }
      }
      return s;
    };
  }],
];
const values: [string, any][] = [["a fraction", 2.5], ["a string", "7"], ["a bigint", 5n], ["undefined", undefined]];
for (const [name, loop] of loops)
  for (const [kind, v] of values) {
    const rows = JSON.parse("[[1,2,3,4,5,6,7,8],[8,7,6,5,4,3,2,1.5]]");
    let shown: string;
    try { const x = loop(rows, v)(); shown = `${typeof x} ${String(x)}`; }
    catch (e) { shown = (e as Error).name; }
    console.log(`${name}, ${kind}: ${shown}`);
  }
