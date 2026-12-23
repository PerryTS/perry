//! The shape of the runtime Worker (`worker_threads.Worker`, the web
//! `Worker` global), in one place. perry-runtime's build script writes
//! both lists into the runtime (as it does the family bits), so neither
//! the runtime nor perry-stdlib links this crate: perry-stdlib's
//! `worker_object` sets the own keys from [`WORKER_OWN_KEYS`] and
//! perry-wpfacts reads them (`members::worker_inherited`), so the
//! compiler's view of a Worker's own keys is the runtime's. The metadata
//! getters of `Worker.prototype` (`threadId`, `threadName`,
//! `resourceLimits`) are accessors of its realm declaration
//! (`node:worker_threads.Worker.prototype`), like every other prototype's.

/// The own keys of every Worker the runtime makes, in the order it sets
/// them (`Object.keys(worker)`).
pub const WORKER_OWN_KEYS: &[&str] = &[
    "stdin",
    "stdout",
    "stderr",
    "performance",
    "getHeapStatistics",
    "cpuUsage",
    "getHeapSnapshot",
    "startCpuProfile",
    "startHeapProfile",
    "postMessage",
    "terminate",
    "reload",
    "ref",
    "unref",
    "on",
    "addListener",
    "once",
    "off",
    "removeListener",
    "addEventListener",
    "removeEventListener",
    "onmessage",
    "onmessageerror",
    "onerror",
];
