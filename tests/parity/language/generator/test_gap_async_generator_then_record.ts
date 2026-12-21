// An async generator's next()/return() promise settles with the iterator
// result: a .then handler reads r.value / r.done (wpfacts AsyncStepDone =
// Promise.resolve(value)). DEADFALSE1: the handler's reads were proven dead.
async function* rows() { yield 1; yield 2; }
const it = rows();
it.next().then((r) => console.log("a", r.value, r.done));
it.return(9).then((r) => console.log("b", r.value, r.done));
it.next().then((r) => console.log("c", r.value, r.done));
async function* empty() { }
empty().next().then((r) => console.log("d", r.value, r.done));
