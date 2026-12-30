// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=17636 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// The `toString` of an encoding object can collect in the middle of a call.
function churn(): number {
  const kept: any[] = [];
  for (let i = 0; i < 40; i++) kept.push({ i, s: "k" + i });
  return kept.length;
}
const encoding = (name: string): any => ({
  toString() {
    churn();
    return name.slice(0, 2) + name.slice(2);
  },
});
const text = (i: number) => "616263" + i;
for (let i = 0; i < 3; i++) {
  for (const name of ["hex", "utf16le", "latin1", "nope"]) {
    try {
      const target = Buffer.alloc(12);
      console.log(name, target.write(text(i), 0, 12, encoding(name)), target);
      console.log(name, JSON.stringify(Buffer.from(text(i)).toString(encoding(name))));
    } catch (error: any) {
      console.log(name, error.code);
    }
  }
}
const nothing = Buffer.alloc(0).toString("hex");
churn();
console.log(JSON.stringify(nothing + "end"), nothing.length);
