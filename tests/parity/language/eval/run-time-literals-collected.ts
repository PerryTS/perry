// parity-env: PERRY_GC_SCHEDULE_SEED=41 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=1 PERRY_GC_INTERP_SAFEPOINTS=1 PERRY_GC_PROTECT_FROMSPACE=1
// The values of a literal and the constants of a scope survive a collection
// between one value and the next.
const text = `
  const make = (i) => ({ id: "id-" + i, list: ["x".repeat(20) + i], deep: { a: "a".repeat(9) + i, b: [i, "b" + i] } });
  const rows = [];
  for (let i = 0; i < n; i++) {
    const row = { first: make(i), second: "s".repeat(12) + i, third: make(i + 1), [\`k\${i}\`]: i };
    rows.push(row);
  }
  const { length } = rows;
  try { length = 0 } catch (e) { rows.push(e.message) }
  return rows;
`;
const rows = new Function("n", text + "//" + process.argv.length)(12);
for (const row of rows) console.log(JSON.stringify(row));
