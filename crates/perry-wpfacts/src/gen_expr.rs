//! Constraint generation, part 2: expressions. `dispatch` routes each HIR
//! variant to the module that models it (`bindings`, `operators`,
//! `properties`, `literals`, `calls`, `classes`); `nodes` and `regions` hold
//! the node and branch-gate helpers they share.

mod bindings;
mod calls;
mod classes;
mod dispatch;
mod literals;
mod nodes;
mod operators;
pub(crate) mod properties;
mod regions;

pub(crate) use nodes::{UNMODELED_OPERAND, WASM_OPERAND};
