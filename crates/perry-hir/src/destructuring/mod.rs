//! Destructuring lowering.
//!
//! Contains functions for lowering destructuring assignments and variable
//! declarations with destructuring patterns.
//!
//! Organized into topical sub-modules:
//! - [`array_fast`] — #10086: the guarded non-iterator arm shared by the
//!   assignment and declaration array-pattern lowerings.
//! - [`helpers`] — small utility predicates / pattern recognizers shared
//!   across the other sub-modules (e.g. `useState` tuple rewrite,
//!   recursive AST scans).
//! - [`assignment_stmt`] — `[a, b] = expr;` lowered as a statement.
//! - [`assignment_expr`] — `[a, b] = expr` lowered as an expression.
//! - [`pattern_binding`] — recursive binding-pattern walker
//!   (`let { a, b } = expr`).
//! - [`var_decl`] — full variable-declaration lowering, including the
//!   destructuring case.

use crate::types::{LocalId, Type};
use anyhow::{anyhow, Result};
use swc_ecma_ast as ast;

use crate::ir::*;
use crate::lower::{lower_expr, LoweringContext};
use crate::lower_patterns::*;
use crate::lower_types::*;

mod array_fast;
pub(crate) use array_fast::{plan_for_unproven_source, spread_free_array_literal};
mod assignment_expr;
mod assignment_stmt;
mod helpers;
mod pattern_binding;
pub(crate) mod var_decl;
mod var_decl_sources;

pub(crate) use assignment_expr::lower_destructuring_assignment;
pub(crate) use assignment_stmt::{
    lower_destructuring_assignment_stmt, lower_destructuring_assignment_stmt_from_local,
};
pub(crate) use helpers::{ast_expr_contains_function_expr, rewrite_use_state_tuple};
pub(crate) use pattern_binding::{
    is_strictly_undefined, lower_array_pattern_binding_guarded, lower_pattern_binding,
    lower_pattern_binding_into,
};
pub(crate) use var_decl::for_init_decl_type;
pub(crate) use var_decl::lower_var_decl_with_destructuring;
pub(crate) use var_decl::native_instance_for_new;
pub(crate) use var_decl_sources::resolvable_native_module_for_spec;
