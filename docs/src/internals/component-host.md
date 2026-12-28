# Component Host

How `perry/component` runs WebAssembly components: which crate does what, who may
run code when, and how ownership crosses the collector. For people who change
those crates. The user's view is [WebAssembly components](../native-libraries/components.md).

## The crates

| Crate | Does |
| --- | --- |
| `perry-wit` | Reads WIT; writes the TypeScript bindings, the manifest and the guest's C adapter |
| `perry-component-host` | The engine: Wasmtime behind a C table (`perry_abi::component_host`), in its own archive |
| `perry-wasi` | The WASI 0.2 and 0.3.0 providers. `PROVENANCE.md` there says what comes from Wasmtime |
| `perry-component-io` | Native I/O for the providers, on the agent's turnloop |
| `perry-runtime/src/component` | The JavaScript side: values, resources, promises, the event-loop pump, the guest's frames |
| `perry-wasm-host` | Separate: core modules for `WebAssembly.*` and `node:wasi`, on wasmi |

The engine and the runtime check each other's `ABI_VERSION`. Raise it with any
change to the table, and build the compiler, the runtime and the engine together.
Guest adapters have their own `GUEST_ABI_VERSION`.

## Threads

One agent owns a component. Only that agent's thread runs guest code, callbacks and
cleanup. A native completion wakes the agent by its identifier, never through a Perry
heap address. No Store, guest pointer or callback reaches the I/O driver.

A guest that waits turns the driver and takes only its own completions. The others
stay queued, so a guest wait never runs JavaScript callbacks or promise reactions.

## Calls

Generated bindings use the persistent driver: calls are queued with
`perry_component_driver_submit`, which runs no guest code, and executed by
`perry_component_driver_poll`. Each call has an invocation number. Callbacks receive
the number of the call they belong to; zero is initialization or the end of the
component. Numbers cross as decimal strings, because a JSON number loses bits.

- Poll once after creating a driver: a module start can already have queued work.
- Read the finished results before dropping the records that poll no longer
  reports as `retained`.
- Dropping a call that has started ends the component. Closing a stream or
  cancelling a write does not.
- A trap, a rejected import or exhausted fuel ends the component. An explicit HTTP
  or WIT error does not.

HTTP handlers use the driver when they are 0.3.0 handlers defined in the
component's root. 0.2 handlers and nested ones run one at a time. This is decided
before initialization, so a fallback never initializes twice.

## Values and the collector

Heap addresses never enter a component. Resources cross as opaque numbers, and the
payload stays in a traced slot while the component owns it.

- Arguments are copied when the call is submitted.
- A transfer is checked as a whole before anything changes owner. A bad argument
  leaves every owner as it was.
- An import's Promise settling does not mean ownership has moved: a borrower may
  still be active. Release a wrapper only on the ownership notification.
- A finalizer runs no guest or JavaScript code. It queues a job that runs between
  calls and checks the resource's generation, so a late job cannot drop a newer
  owner.
- An error from the call wins over an error from the cleanup after it.

## Perry as the guest

The C adapter holds arguments and results in frames (`perry_component_frame_*`). A
frame keeps its values in a traced array, so it can outlive the scope that made it
and end in any order. After each export the adapter runs one checkpoint: finalizers,
`nextTick` and Promise jobs, not timers.

`perry-wit --guest-c` refuses `async` functions, futures and streams. The
`async_guest` example of `perry-wit` generates an experimental adapter for async
functions and resources; its rules are in the comments of
`perry-runtime/src/component/guest`.

## Tests

`scripts/wasi/component_unit_tests.sh` runs the unit tests. `scripts/wasi/component_check.sh`
builds matching archives and runs every acceptance script
(`tests/integration/wasi/component_acceptance/`) with a normal and a moving collector. It needs
Linux and the WASI SDK. In CI these are the `wasi-components` and
`wasi-component-units` jobs.
