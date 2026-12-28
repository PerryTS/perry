//! Copying-GC minor-collection rewrites for the SIDE TABLES (class metadata,
//! symbol registries) — split out of `copying.rs`, which had crossed the
//! 2000-line size gate. Same fixtures and guards as its sibling.

use super::super::*;
use super::support::*;
