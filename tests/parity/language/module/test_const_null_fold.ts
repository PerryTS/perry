// R-FOLD-NULL (CJSGAP C0): a module `const X = null` / `undefined` folds like
// any other literal; every read keeps its JavaScript meaning.
import { EXPORTED_NULL, EXPORTED_UNDEFINED } from "./fixtures/const_null_fold/exp.mjs";

function readEarly(): string {
  try {
    return String(NO_TASK);
  } catch (e) {
    return (e as Error).name;
  }
}
console.log(readEarly());

const NO_TASK = null;
const NO_WORK = undefined;

class Task {
  next: Task | null = NO_TASK;
  isLast(): boolean { return this.next === NO_TASK; }
  missing(x: number | undefined = NO_WORK): string { return typeof x; }
}
const closure = () => NO_TASK === null && NO_WORK === undefined;
const withDefault = (x: unknown = NO_TASK) => x;

const t = new Task();
console.log(t.isLast(), t.missing(), closure(), withDefault(), withDefault(1));
console.log(typeof NO_TASK, typeof NO_WORK, NO_TASK == undefined, NO_TASK === undefined);
console.log(NO_WORK == null, NO_WORK === null, String(NO_TASK) + String(NO_WORK));
console.log(EXPORTED_NULL, EXPORTED_UNDEFINED, EXPORTED_NULL === null, typeof EXPORTED_UNDEFINED);
console.log(readEarly());
