# Module evaluation

The order in which modules run, and how `import()` and `require()` fit in. For changes to module
initializers and to top-level `await`.

**Without top-level `await`** in the program, each module has a plain initializer, and they run one
after the other. The dependencies of the entry run inside its own guarded evaluation
(`<entry>__entry_start`): a module that asks for the entry meanwhile finds it running, and an error
of theirs is the error of the entry.

**With it**, each module has an evaluation record beside its globals, which follows [the algorithm
of the
language](https://tc39.es/ecma262/multipage/ecmascript-language-scripts-and-modules.html#sec-innermoduleevaluation):

- Dependencies are visited in the order of the source, edges of a cycle included. No promise job
  runs between two siblings.
- A module waits for its asynchronous dependencies. Modules that become ready together run in the
  order in which their evaluation started.
- A module that fails rejects the ones that import it, and their bodies never run.
- The static blocks and fields of a class that a module owns are finished after its body and before
  anything that waits for it. An error there rejects the module with that same error.

The capability, the error and the body's promise in a record are GC roots. A record points directly
to its dependencies; there is no table of modules here.

The HIR names the resumable body in `async_init_function`. The analysis follows that edge when the
module runs, so an `import()` inside the body stays reachable.

**`import()`** queues the evaluation and resolves when the whole cycle of the target has finished.
Importing again gives the same record and the same namespace object, also while it is still running.
The evaluation is the fifth promise job after the call, and the promise settles two jobs after it, or
five for the first import of a module. These are the turns of Node's loader: a program can count them.

**An error of an ES module entry** is reported by a promise job too, so jobs that were queued before it
still run, and the `import()` of that entry fails after the report. A CommonJS entry reports at once.

**`require()`** of a program part with top-level `await` throws `ERR_REQUIRE_ASYNC_MODULE`.

## Constants of the built-in modules {#native-module-value-exports}

`node:fs` and the other built-in modules export constants as well as functions. A program that reads
them by a computed name, or through a namespace object, goes through one getter for each module
(`object/native_module/constant_getters.rs`). The compiler installs only the getters that a program
can reach:

- naming a module's export installs that module's getter;
- an unknown module name installs all, and so do code from `eval` or `new Function`, a native addon,
  and a program that can get at `process`, `module` or the global object as a value;
- a computed property name never narrows this: the getter covers all constants of its module.

An alias such as `node:constants` is resolved before the getter is chosen, and each getter passes a
literal module name on. Otherwise one alias would keep every module in the program. The slots hold
only function pointers and are shared by all threads.
