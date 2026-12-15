// The `uikit` module is not built for the host. Include this pure state machine
// directly so host CI can run it.
#[path = "../src/uikit/scroll_mutation_gate.rs"]
mod scroll_mutation_gate;
