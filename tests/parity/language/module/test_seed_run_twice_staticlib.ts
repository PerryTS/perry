// The static seed runs once per agent. An embedder runs
// `js_shape_run_static_seed` itself when it sets up an agent's heap (before
// its native realm bootstrap allocates), and the compiled entry it then calls
// (`perry_module_init`, a browser `__eval_v2`) runs it again. The second call
// must leave the agent as the first left it: under PERRY_SEED_IMAGE_VERIFY
// the first run keyed the function family records, and a second verify of
// the built-in records used to see those keys and abort the program
// ("the adopted built-in records differ from the built ones").
// `run_test_seed_run_twice.sh` links this staticlib into a C host that seeds
// the primary agent and a second thread's agent before their entries, and
// runs the module after the host's seed.
const point = { x: 1, y: 2 };
function make(n: number): () => number {
  return () => n + point.x;
}
const f = make(40);
(f as any).tag = "extended";
console.log("[ts] seed twice: " + JSON.stringify(point) + " " + f() + " " + (f as any).tag);
