`--target web`: `Array.isArray` inside an async function body returns its boolean instead of `undefined` (#15779).

`--target web`: an array pattern over a value that is not an array literal (`for (const [k, v] of pairs)`, `const [a, b] = await Promise.all(...)`) binds its elements again; synchronous code read `undefined` and an async body threw "arrayRecordIndex is not supported".

`--target web`: inside an `async` function body, well-known symbols (`Symbol.iterator`, `Symbol.asyncIterator`, ...), `Symbol()`, `Symbol.for` and `Symbol.keyFor` evaluate to symbols instead of `undefined` (#15956).

WebAssembly/web: property and indexed `++`/`--` updates (`obj.x++`, `o[k]++`, `a[0]--`) inside async function bodies now update the target and return the JS prefix/postfix result instead of evaluating to `undefined`.
