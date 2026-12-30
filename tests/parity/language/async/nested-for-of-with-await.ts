// Nested for-of loops that suspend in the innermost one: every way out of them,
// over literals, arrays and iterators that must be closed.
const later = async (x: any) => x;
const log: any[] = [];
const closing = (name: string, values: any[]) => ({
  *[Symbol.iterator]() {
    try {
      yield* values;
    } finally {
      log.push(`close ${name}`);
    }
  },
});

async function walk(way: string, inner: Iterable<number>) {
  for (const a of ["x", "y"]) {
    for (const b of closing(a, [1, 2])) {
      for (const c of inner) {
        try {
          const got = await later(`${a}${b}${c}`);
          log.push(got);
          if (c === 1 && way === "break") break;
          if (c === 1 && way === "continue") continue;
          if (b === 2 && way === "return") return "returned";
          if (b === 2 && way === "throw") throw new Error("thrown");
          if (b === 2 && way === "reject") await Promise.reject(new Error("rejected"));
        } finally {
          await later(0);
          log.push("finally");
        }
      }
    }
  }
  return "end";
}

for (const way of ["through", "break", "continue", "return", "throw", "reject"]) {
  for (const inner of [[1, 2], new Set([1, 2]), closing("inner", [1, 2])]) {
    const answer = await walk(way, inner).catch((error) => error.message);
    console.log(way, answer, log.splice(0).join(" "));
  }
}

function* pairs(rows: number[][]) {
  for (const row of rows) for (const cell of row) for (const sign of [1, -1]) yield cell * sign;
}
console.log([...pairs([[1, 2], [], [3]])].join());

// The arrays grow while the loops wait.
const rows = [[1], [2]];
const seen: number[] = [];
for (const row of rows) {
  for (const cell of row) {
    seen.push(await later(cell));
    if (cell === 1) row.push(10);
    if (cell === 2) rows.push([3]);
  }
}
console.log(seen.join());
