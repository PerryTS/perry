// A loop that reads entries through a checked reader method and hands them to
// a callback. Its bound is an array length, a uint32 or a BigInt.
class ByLength {
  entities: number[] = [];

  private read(column: any[], index: number, type: number): any {
    if (column === undefined) throw new Error("no column " + type);
    const value = column[index];
    if (value === undefined) throw new Error("no value " + type + " at " + index);
    return value;
  }

  each(column: any[], callback: (entity: number, value: any) => void, filter?: (entity: number) => boolean): void {
    const entities = this.entities;
    const count = entities.length;
    const call = callback;
    for (let i = 0; i < count; i++) {
      const entity = entities[i]!;
      if (filter && !filter(entity)) continue;
      call(entity, this.read(column, i, 1));
    }
  }
}

class ByUint32 {
  entities: number[] = [];

  private read(column: any[], index: number, type: number): any {
    if (column === undefined) throw new Error("no column " + type);
    const value = column[index];
    if (value === undefined) throw new Error("no value " + type + " at " + index);
    return value;
  }

  each(column: any[], limit: number, callback: (entity: number, value: any) => void): void {
    const entities = this.entities;
    const count = limit >>> 0;
    const call = callback;
    for (let i = 0; i < count; i++) {
      const entity = entities[i]!;
      call(entity, this.read(column, i, 1));
    }
  }
}

class ByBigInt {
  entities: number[] = [];

  private read(column: any[], index: number, type: number): any {
    if (column === undefined) throw new Error("no column " + type);
    const value = column[index];
    if (value === undefined) throw new Error("no value " + type + " at " + index);
    return value;
  }

  each(column: any[], callback: (entity: number, value: any) => void): void {
    const entities = this.entities;
    const count = 3n;
    const call = callback;
    for (let i = 0; i < count; i++) {
      const entity = entities[i]!;
      call(entity, this.read(column, i, 1));
    }
  }
}

function filled<T extends { entities: number[] }>(reader: T, count: number): T {
  for (let i = 0; i < count; i++) reader.entities.push(i * 10);
  return reader;
}

function main(): void {
  const reader = filled(new ByLength(), 4);
  const column: any[] = [{ n: 1 }, { n: 2 }, { n: 3 }, { n: 4 }];

  let sum: any = 0;
  reader.each(column, (entity, value) => { sum += entity + value.n; });
  console.log("length", sum);
  sum = 0;
  reader.each(column, (entity, value) => { sum += entity + value.n; }, (entity) => entity !== 10);
  console.log("filtered", sum);
  new ByLength().each(column, () => { console.log("not reached"); });

  // The bound is the length at entry, also when the callback adds entries.
  const growing = filled(new ByLength(), 3);
  const seen: number[] = [];
  growing.each(column, (entity) => { seen.push(entity); growing.entities.push(99); });
  console.log("growing", seen.join(), growing.entities.length);

  // A sum that turns into a string leaves the fast loop once.
  let text: any = 0;
  reader.each([{ n: 1 }, { n: "x" }, { n: 3 }, { n: 4 }], (_entity, value) => { text += value.n; });
  console.log("string", text);

  // The method is replaced on the reader while its loop runs.
  const replaced = filled(new ByLength(), 4);
  const seenValues: number[] = [];
  replaced.each(column, (_entity, value) => {
    seenValues.push(value.n);
    if (value.n === 2) (replaced as any).read = (_column: any[], index: number) => ({ n: 100 + index });
  });
  console.log("replaced", seenValues.join());

  const words = filled(new ByUint32(), 4);
  sum = 0;
  words.each(column, 4, (entity, value) => { sum += entity + value.n; });
  console.log("uint32", sum);
  // -1 >>> 0 is above int32: the loop runs until the reader refuses.
  sum = 0;
  try {
    words.each(column, -1, (_entity, value) => { sum += value.n; });
  } catch (error: any) {
    console.log("above int32", sum, error.message);
  }

  const bigs = filled(new ByBigInt(), 4);
  sum = 0;
  bigs.each(column, (entity, value) => { sum += entity + value.n; });
  console.log("bigint", sum);

  for (const other of [words, bigs] as any[]) other.read = (_column: any[], index: number) => ({ n: 100 + index });
  sum = 0;
  words.each(column, 2, (_entity, value) => { sum += value.n; });
  bigs.each(column, (_entity, value) => { sum += value.n; });
  console.log("replaced before", sum);
}

main();
