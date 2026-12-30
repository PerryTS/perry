// Every structural try path: caught, finally-on-both-edges, nested rethrow,
// return-inside-try, catch-with-finally fail path, loop counter mutation.
// Every throw comes from a callee, which recurses so that it is not inlined: a
// throw under a handler of its own function branches there without the exception
// transport (throw-local-handler.ts), and this program is the transport's subject.
function raise(message: string, depth = 2): never {
  if (depth > 0) raise(message, depth - 1);
  throw new Error(message);
}

function basic(): string {
  try {
    raise("boom");
  } catch (e) {
    return "caught:" + (e as Error).message;
  }
}
console.log(basic());

function finBoth(x: boolean): string {
  let log = "";
  try {
    log += "T";
    if (x) raise("x");
    log += "t";
  } catch {
    log += "C";
  } finally {
    log += "F";
  }
  return log;
}
console.log(finBoth(true), finBoth(false));

function nestedRethrow(): string {
  try {
    try {
      raise("inner");
    } catch (e) {
      raise("outer:" + (e as Error).message);
    }
  } catch (e2) {
    return (e2 as Error).message;
  }
}
console.log(nestedRethrow());

function retInTry(): string {
  let log = "";
  try {
    log += "T";
    return log + "|ret";
  } finally {
    log += "F";
    console.log("finally-ran:" + log);
  }
}
console.log(retInTry());

function catchFinallyFail(): string {
  try {
    try {
      raise("a");
    } catch {
      raise("b");
    } finally {
      console.log("cf-finally");
    }
  } catch (e) {
    return "outer-caught:" + (e as Error).message;
  }
}
console.log(catchFinallyFail());

function volatileHazard(): number {
  let acc = 0;
  for (let i = 0; i < 100; i++) {
    acc += i;
  }
  try {
    acc = 4141;
    acc += 800;
    raise("bump");
  } catch {
    acc += 1;
  }
  return acc;
}
console.log(volatileHazard());

function tryFinallyRepropagates(): string {
  try {
    try {
      raise("keep-me");
    } finally {
      console.log("tf-finally");
    }
  } catch (e) {
    return "repropagated:" + (e as Error).message;
  }
}
console.log(tryFinallyRepropagates());
