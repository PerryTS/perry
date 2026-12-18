//! `PERRY_FACTS_STOP_ON_TOP=1`: stop the process the moment the solver
//! CREATES ⊤ (an unknown value) in a node, and print what that value is.
//!
//! Every arrival of ⊤ in a node passes `Model::add_tokens_s` or
//! `Model::adopt_delivery`; both call `Model::top_created`, which decides
//! whether the arrival is a propagation (⊤ copied along an edge from a node
//! that already holds it: nothing printed) or a creation:
//! - (S) seed: a rule puts ⊤ into the node with no ⊤ input (an unmodeled
//!   builtin result, an extern value, a direct ⊤ token, a rule applied to a
//!   node without ⊤);
//! - (A) amplifier: a rule puts ⊤ into the node because some ⊤ already
//!   exists (a rule applied to a node that holds ⊤, an escape into unknown
//!   code, a throw by unknown code that runs because of ⊤).
//!
//! - (M) marker: the second representation of "unknown": a marker that
//!   reads as ⊤ (`Model::set_marker_top`, DECISIONS 42/119) is made, or a
//!   token is marked escaped so that beside ⊤ it is that ⊤
//!   (`escaped_beside_top`, `mark_escaped`).
//!
//! Every block names a program line: every node carries, from its
//! creation, the program position of the expression it stands for
//! (`StopTop::node_pos`). Generation records the expression it walks; a rule
//! records the position of the expression that attached it
//! (`StopTop::cons_pos`), and a node the solver makes while it applies the
//! rule carries that position. The rule applications that made a node are
//! listed as `via:` steps (`StopTop::node_from`). A node made with no
//! position is a bug of its creation site: the block names that site.
//!
//! `PERRY_FACTS_STOP_ON_TOP_SKIP=<n>`: pass the first n creations, stop at
//! creation n+1. `PERRY_FACTS_STOP_ON_TOP_CLASS=<letters of S, A, M>`
//! (default all).
//! The process exits with code 86 after printing one block to stderr.
//! Off: `Model::stop_top` is `None`, and nothing of this runs.
//!
//! `PERRY_FACTS_STOP_ON_ANYKEY=1` (CASCADE): stop at the first write of
//! EVERY key of a runtime object (`Object.prototype`, a builtin prototype
//! or namespace: `Model::native_writes` under no key). No model of the
//! runtime writes one under a key it does not name, so each such write is
//! a coarse model to make exact, found one at a time. The block names the
//! operation, its program position, the rule and the node it runs on (with
//! the solver line that made the node: the builtin model), the native call
//! in progress, and the nodes that sent the object there. Exit code 87.
//! `PERRY_FACTS_STOP_ON_ANYKEY_SKIP=<n>` passes the first n. Alone it stops
//! on no ⊤ creation; with `PERRY_FACTS_STOP_ON_TOP=1` it stops on both.

use crate::model::{CallId, Cons, Model, NodeId, Tok, NO_NODE, TOP};
use crate::pts::FxHashMap;
use std::panic::Location;
use std::sync::Mutex;

pub const NOPOS: (u32, u32) = (u32::MAX, u32::MAX);
/// Module tag of a shared operation's position: `(SHARED, id)` names
/// `StopTop::shared[id]`, an operation made once for every caller (an
/// implicit-protocol touch per (value, protocol)); its callers carry the
/// program positions.
pub const SHARED: u32 = u32::MAX - 1;

#[derive(Default)]
pub struct StopTop {
    skip: u64,
    seen: u64,
    /// `PERRY_FACTS_STOP_ON_ANYKEY`: stop at an any-key write of a runtime
    /// object (`Model::anykey_trace`), past the first `anykey_skip`.
    anykey: bool,
    anykey_skip: u64,
    anykey_seen: u64,
    /// bit 1: stop on S, bit 2: stop on A, bit 4: stop on M.
    class: u8,
    capture: bool,
    done: bool,
    pub(crate) paths: Vec<String>,
    /// CJS modules are parsed WRAPPED (a prefix of `prefix` lines before the
    /// body), so their offsets are in wrapped text: module -> (wrapped text,
    /// prefix lines). A position in such a module is located in the wrapped
    /// text and the prefix lines are deducted, which names the file's line.
    pub(crate) wrapped: FxHashMap<u32, (String, u32)>,
    /// The (module, byte offset) generation is at: the innermost expression
    /// that carries a source offset.
    pub(crate) gen_pos: (u32, u32),
    pub(crate) node_pos: Vec<(u32, u32)>,
    /// A node made without a program position (by the solver, after
    /// generation): the node whose rule was running, and that rule.
    pub(crate) node_from: Vec<(NodeId, Option<Cons>)>,
    pub(crate) fn_pos: FxHashMap<u32, (u32, u32)>,
    /// Named ⊤ holders (`Model::top_val` under the switch): why, the solver
    /// line that made it, the program position.
    pub(crate) topvals: FxHashMap<NodeId, (String, &'static Location<'static>, (u32, u32))>,
    /// The rule being applied (`Model::apply_tokens` loops): its node.
    pub(crate) rule: Option<(NodeId, Cons)>,
    /// The program position of the rule being applied (`cons_pos`).
    pub(crate) rule_pos: (u32, u32),
    /// The program position of each attached rule, by (node, index in its
    /// `cons`): the expression generation walks when it attaches it, else
    /// the position of the rule whose application attached it.
    pub(crate) cons_pos: FxHashMap<(NodeId, u32), (u32, u32)>,
    /// A node made outside a program expression: the solver line that made it.
    pub(crate) node_at: FxHashMap<NodeId, &'static Location<'static>>,
    /// Operations attached with no program position, by (solver line, kind
    /// of operation, solver context): each one a bug of that line.
    pub(crate) nopos: FxHashMap<(&'static Location<'static>, &'static str, &'static str), u64>,
    /// The solver line that attached a rule with no position, by (node, index).
    pub(crate) cons_at: FxHashMap<(NodeId, u32), &'static Location<'static>>,
    /// The program position of each copy edge. Keyed by the pair, not `a << 32 | b`:
    /// FxHasher buckets by the low bits, so every edge into one node collided.
    pub(crate) edge_pos: FxHashMap<(NodeId, NodeId), (u32, u32)>,
    /// A copy edge made with no program position, keyed as `edge_pos`: the
    /// solver line that made it, the rule being applied and the phase.
    pub(crate) edge_at: FxHashMap<
        (NodeId, NodeId),
        (
            &'static Location<'static>,
            Option<(NodeId, Cons)>,
            &'static str,
        ),
    >,
    /// Shared operations: what each is, and its callers' positions (program
    /// positions or `(SHARED, id)` of the shared operation that asked).
    pub(crate) shared: Vec<(String, Vec<(u32, u32)>)>,
    pub(crate) shared_key: FxHashMap<(Tok, crate::model::Protocol), u32>,
    /// The shared operation being built (`Model::implicit`), else NOPOS.
    pub(crate) shared_pos: (u32, u32),
    /// The rule's index in its node's rules.
    pub(crate) rule_ci: u32,
    /// `add_top` / `top_val` count their own operation.
    pub(crate) quiet_top: bool,
    /// The HIR expression variant generation walks (`variant`).
    pub(crate) gen_kind: &'static str,
    /// Generation operations without a position, by HIR expression variant
    /// (the variant that carries no source offset).
    pub(crate) gen_gap: FxHashMap<&'static str, u64>,
    /// HIR operations of the site-identity kinds whose own offset is 0
    /// (`unlocated_kind`), by kind: the lowering gaps left to close.
    pub(crate) self_gap: FxHashMap<&'static str, u64>,
    /// The solver phase running (`Model::prof_mark`).
    pub(crate) phase: &'static str,
    /// Escapes in progress: (token, reason id, node the rule ran on).
    pub(crate) esc: Vec<(Tok, u32, NodeId)>,
    /// Native calls in progress: (call, callee token), innermost last.
    pub(crate) natives: Vec<(CallId, Tok)>,
    /// The escape a native hands to unknown code while it raises the
    /// native's throw region (`escape_at`): (token, reason id).
    pub(crate) hand: Option<(Tok, u32)>,
    /// The origin `Model::add_top` names while it adds ⊤.
    pub(crate) why: Option<String>,
    /// `PERRY_TOPSTOP_TOPFROM=1`: the ⊤ chain of an input that holds ⊤.
    topfrom: bool,
    /// Under `topfrom`: the first arrival of ⊤ in each node: its sender
    /// (`cur_src`), the reason named, the rule running, the solver line,
    /// the origin `add_top` names and the escape that runs (if any).
    top_from: FxHashMap<
        NodeId,
        (
            NodeId,
            u32,
            Option<(NodeId, Cons)>,
            &'static Location<'static>,
            String,
        ),
    >,
    /// Tests (`tests::amp_flow`): every ⊤ creation is recorded here and the
    /// solve goes on (nothing printed, no exit).
    #[cfg(test)]
    pub(crate) flow: Option<Vec<FlowArrival>>,
    /// `PERRY_FACTS_STOP_AT_UNKNOWN` / `PERRY_FACTS_UNKNOWN_SEEDS`
    /// (`unknown_seeds`): where each ⊤ is born and what it reaches.
    pub(crate) seeds: Option<Box<crate::unknown_seeds::Seeds>>,
}

/// One ⊤ creation in flow record mode: its class (1 S, 2 A, 4 M), the node
/// (`NO_NODE` for a marker), the marked token, the rule that ran (its
/// node and constraint), and the solver line.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct FlowArrival {
    pub class: u8,
    pub node: NodeId,
    pub rule: Option<(NodeId, Cons)>,
    pub what: String,
    pub at: &'static Location<'static>,
}

#[cfg(test)]
thread_local! {
    static FLOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: the next solves on this thread record every ⊤ creation
/// (`StopTop::flow`) instead of stopping.
#[cfg(test)]
pub(crate) fn flow_on(on: bool) {
    FLOW.with(|f| f.set(on));
}

thread_local! {
    /// Per thread: a test that captures sees only the blocks of its own solve.
    static CAPTURE: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    /// Per thread: the next solves capture the any-key write blocks
    /// (`StopTop::anykey`) and stop on no ⊤ creation.
    static ANYKEY_CAPTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: capture every any-key write onto a runtime object (the
/// `PERRY_FACTS_STOP_ON_ANYKEY` check) instead of exiting; `take_captured`
/// returns the blocks.
pub fn capture_anykey_on() {
    ANYKEY_CAPTURE.with(|c| c.set(true));
    capture_on();
}

/// Tests: run the switch without exiting; `take_captured` returns the block.
pub fn capture_on() {
    CAPTURE.with_borrow_mut(|c| *c = Some(Vec::new()));
}

pub fn take_captured() -> Vec<String> {
    ANYKEY_CAPTURE.with(|c| c.set(false));
    CAPTURE.with_borrow_mut(|c| c.take()).unwrap_or_default()
}

/// The 1-based (line, column) of byte `o` of `src` (clamped to its end), and
/// the byte where its line starts.
pub(crate) fn locate(src: &[u8], o: usize) -> (usize, usize, usize) {
    let o = o.min(src.len());
    let line = 1 + src[..o].iter().filter(|&&c| c == b'\n').count();
    let ls = src[..o]
        .iter()
        .rposition(|&c| c == b'\n')
        .map_or(0, |i| i + 1);
    (line, 1 + o - ls, ls)
}

pub(crate) type RuleSaved = (Option<(NodeId, Cons)>, (u32, u32), (u32, u32), u32);

impl StopTop {
    pub(crate) fn from_env(paths: Vec<String>) -> Option<Box<StopTop>> {
        #[cfg(test)]
        if FLOW.with(|f| f.get()) {
            return Some(Box::new(StopTop {
                class: 7,
                paths,
                gen_pos: NOPOS,
                rule_pos: NOPOS,
                flow: Some(Vec::new()),
                ..Default::default()
            }));
        }
        let capture = CAPTURE.with_borrow(|c| c.is_some());
        let anykey_capture = ANYKEY_CAPTURE.with(|c| c.get());
        let anykey = anykey_capture
            || std::env::var("PERRY_FACTS_STOP_ON_ANYKEY").ok().as_deref() == Some("1");
        let top = (capture && !anykey_capture)
            || std::env::var("PERRY_FACTS_STOP_ON_TOP").ok().as_deref() == Some("1");
        let seeds = crate::unknown_seeds::Seeds::from_env();
        if !top && !anykey && seeds.is_none() {
            return None;
        }
        let anykey_skip = std::env::var("PERRY_FACTS_STOP_ON_ANYKEY_SKIP")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let skip = std::env::var("PERRY_FACTS_STOP_ON_TOP_SKIP")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let class = match std::env::var("PERRY_FACTS_STOP_ON_TOP_CLASS") {
            Ok(v) if !v.is_empty() => {
                let mut c = 0u8;
                for ch in v.chars() {
                    c |= match ch {
                        'S' => 1,
                        'A' => 2,
                        'M' => 4,
                        _ => {
                            eprintln!(
                                "PERRY_FACTS_STOP_ON_TOP_CLASS: letters S, A, M only (got {v:?})"
                            );
                            std::process::exit(2);
                        }
                    };
                }
                c
            }
            _ => 7,
        };
        // Any-key check or seeds alone: no ⊤ creation stops here.
        let class = if top { class } else { 0 };
        Some(Box::new(StopTop {
            skip,
            class,
            anykey,
            anykey_skip,
            capture,
            paths,
            gen_pos: NOPOS,
            rule_pos: NOPOS,
            topfrom: std::env::var_os("PERRY_TOPSTOP_TOPFROM").is_some(),
            shared_pos: NOPOS,
            seeds,
            ..Default::default()
        }))
    }

    /// Rule `c` (index `ci` of node `n`'s rules) starts to apply: the rule,
    /// its position and the shared operation before it, to restore after
    /// (`leave_rule`).
    pub(crate) fn enter_rule(&mut self, n: NodeId, c: Cons, ci: u32) -> RuleSaved {
        let p = self.cons_pos.get(&(n, ci)).copied().unwrap_or(NOPOS);
        (
            self.rule.replace((n, c)),
            std::mem::replace(&mut self.rule_pos, p),
            std::mem::replace(&mut self.shared_pos, NOPOS),
            std::mem::replace(&mut self.rule_ci, ci),
        )
    }

    pub(crate) fn leave_rule(&mut self, r: RuleSaved) {
        (self.rule, self.rule_pos, self.shared_pos, self.rule_ci) = r;
    }

    /// A step recorded at program position `p` runs now (a generation step
    /// deferred until summaries exist, an instance's copy of its body's
    /// rule): what it attaches and makes stands at `p`, not at the rule or
    /// expression running when it is replayed. Restore with `replay_done`.
    pub(crate) fn replay_at(&mut self, p: (u32, u32)) -> ((u32, u32), (u32, u32)) {
        (
            std::mem::replace(&mut self.gen_pos, p),
            std::mem::replace(&mut self.rule_pos, p),
        )
    }

    pub(crate) fn replay_done(&mut self, saved: ((u32, u32), (u32, u32))) {
        (self.gen_pos, self.rule_pos) = saved;
    }

    /// The program position of node `n` (`node_pos`).
    pub(crate) fn pos_of(&self, n: NodeId) -> (u32, u32) {
        self.node_pos.get(n as usize).copied().unwrap_or(NOPOS)
    }

    /// The program position of what runs now: the shared operation being
    /// built, else the expression that attached the rule being applied
    /// (also when generation replays it), else the expression generation
    /// walks.
    pub(crate) fn cur_pos(&self) -> (u32, u32) {
        if self.shared_pos != NOPOS {
            self.shared_pos
        } else if self.rule.is_some() {
            self.rule_pos
        } else {
            self.gen_pos
        }
    }

    /// The shared operation of `key` (made at its first request), with the
    /// caller `p` added.
    pub(crate) fn shared_call(
        &mut self,
        key: (Tok, crate::model::Protocol),
        what: impl FnOnce() -> String,
        p: (u32, u32),
    ) -> u32 {
        let id = match self.shared_key.get(&key) {
            Some(&id) => id,
            None => {
                let id = self.shared.len() as u32;
                self.shared.push((what(), Vec::new()));
                self.shared_key.insert(key, id);
                id
            }
        };
        let cs = &mut self.shared[id as usize].1;
        if !cs.contains(&p) {
            cs.push(p);
        }
        id
    }
}

/// The variant name of an HIR expression (its Debug text up to the first
/// non-identifier byte), interned.
pub(crate) fn variant(e: &impl std::fmt::Debug, pre: &str) -> &'static str {
    use std::fmt::Write;
    struct W([u8; 40], usize);
    impl Write for W {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            for &c in s.as_bytes() {
                if !(c.is_ascii_alphanumeric() || c == b'_') || self.1 == self.0.len() {
                    return Err(std::fmt::Error);
                }
                self.0[self.1] = c;
                self.1 += 1;
            }
            Ok(())
        }
    }
    let mut w = W([0; 40], 0);
    let _ = write!(w, "{e:?}");
    let name = format!("{pre}{}", std::str::from_utf8(&w.0[..w.1]).unwrap_or("?"));
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut v = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&n) = v.iter().find(|&&n| n == name) {
        return n;
    }
    let n: &'static str = Box::leak(name.into_boxed_str());
    v.push(n);
    n
}

/// The byte offset an expression carries (0: built by the compiler with
/// no source position).
/// The site-identity kind of `e` when its own source offset is 0 (the
/// census of `nopos-self`); `None` when located or of another kind.
pub(crate) fn unlocated_kind(e: &perry_hir::Expr) -> Option<&'static str> {
    use perry_hir::Expr;
    Some(match e {
        Expr::Call { byte_offset: 0, .. } if perry_hir::tdz_check::is_dead_zone_op(e) => "TdzCheck",
        Expr::Call { byte_offset: 0, .. } => "Call",
        Expr::CallSpread { byte_offset: 0, .. } => "CallSpread",
        Expr::PropertyGet { byte_offset: 0, .. } => "PropertyGet",
        Expr::PropertySet { byte_offset: 0, .. } => "PropertySet",
        Expr::PropertyUpdate { byte_offset: 0, .. } => "PropertyUpdate",
        Expr::IndexGet { byte_offset: 0, .. } => "IndexGet",
        Expr::IndexSet { byte_offset: 0, .. } => "IndexSet",
        Expr::IndexUpdate { byte_offset: 0, .. } => "IndexUpdate",
        Expr::IndexGet {
            element_offset: 0, ..
        } => "IndexGet.element",
        Expr::IndexSet {
            element_offset: 0, ..
        } => "IndexSet.element",
        Expr::NativeMethodCall { byte_offset: 0, .. } => "NativeMethodCall",
        Expr::New { byte_offset: 0, .. } => "New",
        Expr::StaticMethodCall { byte_offset: 0, .. } => "StaticMethodCall",
        Expr::ObjectSuperMethodCall { byte_offset: 0, .. } => "ObjectSuperMethodCall",
        _ => return None,
    })
}

/// The site-identity kind of an HIR expression for the census: its variant
/// name, except a dead-zone operation, which is its own kind (`TdzCheck`).
pub(crate) fn expr_kind(e: &perry_hir::Expr) -> &'static str {
    if perry_hir::tdz_check::is_dead_zone_op(e) {
        "TdzCheck"
    } else {
        variant(e, "")
    }
}

pub(crate) fn expr_offset(e: &perry_hir::Expr) -> Option<u32> {
    e.byte_offset().filter(|&o| o != 0)
}

impl Model {
    /// The solver context running now (census of position-less operations).
    pub(crate) fn pos_ctx(&self) -> &'static str {
        let Some(s) = self.stop_top.as_ref() else {
            return "";
        };
        if self.rel_phase == b'G' && s.rule.is_none() {
            "generation"
        } else if s.rule.is_some() {
            "rule"
        } else if !s.esc.is_empty() {
            "escape"
        } else if self.cur_src != NO_NODE {
            "sender"
        } else if s.phase.is_empty() {
            "worklist"
        } else {
            s.phase
        }
    }

    /// Run `f`; the shared operation it opens (`implicit_throw`) ends with it.
    pub(crate) fn shared_scope<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let sp = self.stop_top.as_ref().map(|s| s.shared_pos);
        let r = f(self);
        if let (Some(p), Some(s)) = (sp, self.stop_top.as_mut()) {
            s.shared_pos = p;
        }
        r
    }

    /// An operation of `kind` made at `at` with no program position.
    /// Inside a rule that itself has no position the operation inherits
    /// that rule's bug (`-inherited`), counted apart from the roots.
    pub(crate) fn note_nopos(&mut self, at: &'static Location<'static>, kind: &'static str) {
        let ctx = self.pos_ctx();
        if let Some(s) = self.stop_top.as_mut() {
            let kind = if s.rule.is_some() && s.shared_pos == NOPOS {
                match kind {
                    "cons" => "cons-inherited",
                    "edge" => "edge-inherited",
                    "top" => "top-inherited",
                    "topval" => "topval-inherited",
                    _ => "other-inherited",
                }
            } else {
                if s.rule.is_none()
                    && s.gen_pos == NOPOS
                    && !s.gen_kind.is_empty()
                    && !kind.starts_with("edge")
                {
                    *s.gen_gap.entry(s.gen_kind).or_default() += 1;
                }
                kind
            };
            *s.nopos.entry((at, kind, ctx)).or_default() += 1;
        }
    }

    /// The program positions a shared operation's callers reach (through
    /// the shared operations that asked for it), deduplicated, in order.
    fn shared_program_callers(&self, id: u32) -> Vec<(u32, u32)> {
        let s = self.stop_top.as_ref().unwrap();
        let mut out = Vec::new();
        let mut seen = vec![false; s.shared.len()];
        let mut q = std::collections::VecDeque::from([id]);
        seen[id as usize] = true;
        while let Some(i) = q.pop_front() {
            for &p in &s.shared[i as usize].1 {
                if p.0 == SHARED {
                    if !seen[p.1 as usize] {
                        seen[p.1 as usize] = true;
                        q.push_back(p.1);
                    }
                } else if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// `PERRY_FACTS_ANYKEY_TRACE=1` (with `PERRY_FACTS_STOP_ON_TOP=1`, which
    /// records the positions): a write of EVERY key of the runtime object
    /// `t` first recorded, with the operation and its program position.
    /// Such a write makes each member read of `t` opaque.
    /// `PERRY_FACTS_STOP_ON_ANYKEY=1`: the same block, with where the
    /// object came from, and the process stops (exit 87; tests capture it).
    pub(crate) fn anykey_trace(&mut self, t: crate::model::Tok, what: &str) {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let trace = *ON
            .get_or_init(|| std::env::var_os("PERRY_FACTS_ANYKEY_TRACE").is_some_and(|v| v == "1"));
        let Some(s) = self.stop_top.as_ref() else {
            return;
        };
        if !trace && !s.anykey {
            return;
        }
        let mut b = format!("ANYKEY {what} on {}\n", self.tok_words(t));
        let rule = match &s.rule {
            Some((rn, c)) => format!(
                "rule {} on node {}",
                c.kind_name(),
                self.node_words_short(*rn)
            ),
            None => "generation".into(),
        };
        self.push_op_where(&mut b, s.cur_pos(), &rule);
        b.push_str(&format!("  by:      {rule}\n"));
        if !s.anykey {
            eprint!("{b}");
            return;
        }
        self.push_anykey_origin(&mut b, t);
        let s = self.stop_top.as_mut().unwrap();
        s.anykey_seen += 1;
        if s.anykey_seen <= s.anykey_skip {
            return;
        }
        if s.capture {
            CAPTURE.with_borrow_mut(|c| {
                if let Some(v) = c.as_mut() {
                    v.push(b);
                }
            });
            return;
        }
        eprint!("{b}");
        std::process::exit(87);
    }

    /// The any-key check's provenance lines: the node the rule runs on
    /// (its label, the solver line that made it, whether a widened builtin
    /// run shares it: NATIVE-SITE), the native call in progress, the phase,
    /// and the nodes that sent `t` to the rule's node.
    fn push_anykey_origin(&self, b: &mut String, t: crate::model::Tok) {
        let s = self.stop_top.as_ref().unwrap();
        if let Some(&(c, f)) = s.natives.last() {
            let cs = &self.calls[c as usize];
            b.push_str(&format!(
                "  native:  call {c} into {} (the model running) at {}\n",
                self.tok_name(f),
                self.pos_text(self.node_program_pos(cs.ret))
            ));
            // The solver line that minted the call (`PERRY_FACTS_WHY=1`).
            if let Some(l) = self.mint_loc(c) {
                b.push_str(&format!("  minted:  by {}:{}\n", l.file(), l.line()));
            }
            // An instance's call: the summary call it renames, and so on up
            // to the program call (its position names the source).
            let mut t = c;
            for _ in 0..8 {
                let Some(&up) = self.sum.tmpl_of.get(&t) else {
                    break;
                };
                let pos = self
                    .calls
                    .get(up as usize)
                    .map_or(NOPOS, |uc| self.node_program_pos(uc.ret));
                b.push_str(&format!("  tmpl:    call {up} at {}\n", self.pos_text(pos)));
                t = up;
            }
            // A call a native made (`Model::chain_call`): the solver line
            // that made it and the root program call it runs under.
            if let Some((k, _)) = self.chain_calls.iter().find(|(_, v)| v.0 == c) {
                let root = k.0;
                let rp = self
                    .calls
                    .get(root as usize)
                    .map_or(NOPOS, |rc| self.node_program_pos(rc.ret));
                b.push_str(&format!(
                    "  made:    by {}:{} under root call {root} at {}{}\n",
                    k.1.file(),
                    k.1.line(),
                    self.pos_text(rp),
                    if self.finite_fallback {
                        " (finite fallback)"
                    } else {
                        ""
                    }
                ));
            }
            for (i, &a) in cs.args.iter().enumerate().take(3) {
                let nd = &self.nodes[a as usize];
                let toks: Vec<String> = nd
                    .pts
                    .to_sorted()
                    .into_iter()
                    .take(3)
                    .map(|t| self.tok_name(t))
                    .collect();
                b.push_str(&format!(
                    "  arg {i}:   node {a} `{}` {} values {toks:?} prim {:#x}{}\n",
                    self.labels[a as usize],
                    nd.pts.len(),
                    nd.prim,
                    self.call_lit
                        .get(&c)
                        .filter(|_| i == 0)
                        .map_or(String::new(), |&k| format!(
                            " literal {:?}",
                            self.atoms[k as usize]
                        ))
                ));
            }
            // The callee nodes (a `Cons::Call` of the call, or of the
            // summary call it renames): label, solver line, values.
            let mut targets = vec![c];
            targets.extend(self.sum.tmpl_of.get(&c).copied());
            for (n, nd) in self.nodes.iter().enumerate() {
                if !nd.cons.iter().any(
                    |k| matches!(k, crate::model::Cons::Call { call } if targets.contains(call)),
                ) {
                    continue;
                }
                let toks: Vec<String> = nd
                    .pts
                    .to_sorted()
                    .into_iter()
                    .take(4)
                    .map(|t| self.tok_name(t))
                    .collect();
                let s = self.stop_top.as_ref().unwrap();
                let at = s
                    .node_at
                    .get(&(n as NodeId))
                    .map_or(String::new(), |l| format!("{}:{}", l.file(), l.line()));
                b.push_str(&format!(
                    "  callee:  node {n} `{}` made at {at} at {} {} values {toks:?}\n",
                    self.labels[n],
                    self.pos_text(self.node_program_pos(n as NodeId)),
                    nd.pts.len()
                ));
            }
            if let crate::model::ThisArg::Node(n) = cs.this {
                b.push_str(&format!(
                    "  this:    node {n} `{}` at {} ({} values)\n",
                    self.labels[n as usize],
                    self.pos_text(self.node_program_pos(n)),
                    self.nodes[n as usize].pts.len()
                ));
            }
        }
        b.push_str(&format!(
            "  phase:   {} widened={}\n",
            s.phase, self.widened
        ));
        let Some((rn, _)) = s.rule else {
            return;
        };
        let made = |n: NodeId| {
            s.node_at.get(&n).map_or_else(
                || "generation".to_string(),
                |l| format!("{}:{}", l.file(), l.line()),
            )
        };
        b.push_str(&format!(
            "  node:    {rn} `{}` made at {} native_shared={} ({} values)\n",
            self.labels[rn as usize],
            made(rn),
            self.nodes[rn as usize].native_shared(),
            self.nodes[rn as usize].pts.len()
        ));
        let mut k = 0;
        for (a, nd) in self.nodes.iter().enumerate() {
            if nd.succ.contains(&rn) && nd.pts.contains_tok(t) {
                k += 1;
                if k > 8 {
                    continue;
                }
                let a = a as NodeId;
                b.push_str(&format!(
                    "  from:    node {a} `{}` made at {} native_shared={} at {}\n",
                    self.labels[a as usize],
                    made(a),
                    nd.native_shared(),
                    self.pos_text(self.node_program_pos(a))
                ));
            }
        }
        if k > 8 {
            b.push_str(&format!("  from:    ... {} more\n", k - 8));
        }
        if k == 0 {
            b.push_str("  from:    no copy edge holds it (put there by a rule or a model)\n");
        }
    }

    /// `where:` / `source:` of the operation running at the stop: its
    /// program position; a shared operation's callers; a position-less one
    /// is a bug named by the line that attached it.
    fn push_op_where(&self, b: &mut String, p: (u32, u32), what: &str) {
        let s = self.stop_top.as_ref().unwrap();
        if p == NOPOS {
            let at = s
                .rule
                .and_then(|(rn, _)| s.cons_at.get(&(rn, s.rule_ci)))
                .map_or_else(|| "?".to_string(), |l| format!("{}:{}", l.file(), l.line()));
            b.push_str(&format!(
                "  where:   BUG: {what} has no program position (attached at {at}): its creation site must record one\n"
            ));
            return;
        }
        if p.0 == SHARED {
            let (w, own) = &s.shared[p.1 as usize];
            let cs = self.shared_program_callers(p.1);
            b.push_str(&format!(
                "  where:   shared operation: {w} (made once; {} direct requests, {} program callers)\n",
                own.len(),
                cs.len()
            ));
            for (i, &c) in cs.iter().enumerate() {
                if i == 5 {
                    b.push_str(&format!("  caller:  ... {} more\n", cs.len() - 5));
                    break;
                }
                b.push_str(&format!(
                    "  caller:  {}  {}\n",
                    self.pos_text(c),
                    self.source_line(c).unwrap_or_default()
                ));
            }
            return;
        }
        b.push_str(&format!("  where:   {}\n", self.pos_text(p)));
        if let Some(l) = self.source_line(p) {
            b.push_str(&format!("  source:  {l}\n"));
        }
    }

    /// The copy edges into `n`, with their program positions.
    fn push_fed_by(&self, b: &mut String, n: NodeId) {
        let s = self.stop_top.as_ref().unwrap();
        let mut ps: Vec<(u32, u32)> = Vec::new();
        let mut nopos: Vec<NodeId> = Vec::new();
        let mut k = 0usize;
        for (a, nd) in self.nodes.iter().enumerate() {
            if nd.succ.contains(&n) {
                k += 1;
                let p = s
                    .edge_pos
                    .get(&(a as NodeId, n))
                    .copied()
                    .unwrap_or(NOPOS);
                if p == NOPOS {
                    nopos.push(a as NodeId);
                }
                if !ps.contains(&p) {
                    ps.push(p);
                }
            }
        }
        if k == 0 {
            return;
        }
        b.push_str(&format!(
            "  fed by:  {k} copy edges into node {n}, {} positions\n",
            ps.len()
        ));
        for &p in ps.iter().take(5) {
            b.push_str(&format!(
                "  edge:    {}  {}\n",
                self.pos_text(p),
                self.source_line(p).unwrap_or_default()
            ));
        }
        if ps.len() > 5 {
            b.push_str(&format!("  edge:    ... {} more\n", ps.len() - 5));
        }
        // An edge with no position: where it comes from and the solver
        // line that made it (each one a position bug of that line).
        for &a in nopos.iter().take(5) {
            let (at, rule, phase) = match s.edge_at.get(&(a as NodeId, n)) {
                Some(&(l, r, ph)) => (format!("{}:{}", l.file(), l.line()), r, ph),
                None => ("(not recorded)".to_string(), None, ""),
            };
            b.push_str(&format!(
                "  nopos:   from {} ({} values); made at {at} in phase {phase}{}\n",
                self.node_words(a),
                self.nodes[a as usize].pts.len(),
                rule.map_or(String::new(), |(rn, c)| format!(
                    ", rule {c:?} on node {rn}"
                ))
            ));
        }
    }

    /// ⊤ just arrived in `n` (`cur_src`/`cur_why`: what sent it; `at`: the
    /// solver line). Decides propagation / S / A; stops at a counted
    /// creation.
    pub(crate) fn top_created(&mut self, n: NodeId, at: &'static Location<'static>) {
        let Some(s) = self.stop_top.as_ref() else {
            return;
        };
        // A ⊤ holder (`TOPVAL`, `top_val`) is no program value.
        if s.done
            || n == self.top_tok_node
            || self.labels[n as usize] == "TOPVAL"
            || s.topvals.contains_key(&n)
        {
            return;
        }
        if s.topfrom {
            let (src, why) = (self.cur_src, self.cur_why);
            if !s.top_from.contains_key(&n) {
                let mut o = s
                    .why
                    .clone()
                    .map_or(String::new(), |w| format!(" origin \"{w}\""));
                if let Some((t, r, sink)) = s.esc.last().copied() {
                    o += &format!(
                        " during escape of {} ({}) on node {sink} `{}`",
                        self.tok_name(t),
                        self.reason_text(r),
                        self.labels[sink as usize]
                    );
                }
                let s = self.stop_top.as_mut().unwrap();
                let rule = s.rule;
                s.top_from.insert(n, (src, why, rule, at, o));
            }
        }
        let s = self.stop_top.as_ref().unwrap();
        let src = self.cur_src;
        let why = self.cur_why;
        let src_ok = src != NO_NODE && (src as usize) < self.nodes.len();
        let src_top = src_ok && self.nodes[src as usize].pts.contains_tok(TOP);
        let rule = s.rule.filter(|&(rn, _)| rn == src);
        // The rule that runs, also when its body sends from another node.
        let rule_any = s.rule;
        let esc = s.esc.last().copied();
        let wtext = if why != u32::MAX {
            Some(self.reason_text(why))
        } else {
            s.why.clone()
        };
        // (class, rule name, trigger)
        let (class, rule_name, trigger): (u8, String, Option<String>) =
            if src_ok && (src == self.top_tok_node || s.topvals.contains_key(&src)) {
                let w = match s.topvals.get(&src) {
                    Some((w, l, p)) => format!(
                        "named unknown value \"{w}\" (made at {}:{}; program position {})",
                        l.file(),
                        l.line(),
                        self.pos_text(*p)
                    ),
                    None => "the shared unknown value (no named origin)".into(),
                };
                (1, w, None)
            } else if let Some((t, r, sink)) = esc {
                let tr = format!(
                    "escape of {} into unknown code: {}; the rule ran on node {}",
                    self.tok_name(t),
                    self.reason_text(r),
                    self.node_words(sink)
                );
                let rn = match rule {
                    Some((_, c)) => format!("escape ({})", c.kind_name()),
                    None => "escape".into(),
                };
                let rn = match &wtext {
                    Some(w) => format!("{rn}: {w}"),
                    None => rn,
                };
                (2, rn, Some(tr))
            } else if let Some(w) = wtext {
                let w = match rule {
                    Some((_, c)) => format!("{w} [rule {}]", c.kind_name()),
                    None => w,
                };
                if src_top {
                    (
                        2,
                        w,
                        Some(format!("already unknown: {}", self.node_words(src))),
                    )
                } else {
                    (1, w, None)
                }
            } else if let Some((_, c)) = rule {
                if src_top {
                    (
                        2,
                        format!("rule {} applied to a node that holds ⊤", c.kind_name()),
                        Some(format!("already unknown: {}", self.node_words(src))),
                    )
                } else {
                    (
                        1,
                        format!("rule {} (input holds no ⊤)", c.kind_name()),
                        Some(format!("rule input: {}", self.node_words(src))),
                    )
                }
            } else if src_top {
                // An edge copy from a node that holds ⊤: propagation.
                self.seed_copied(n, src);
                return;
            } else if src == NO_NODE {
                (1, "direct ⊤ token".into(), None)
            } else {
                (
                    1,
                    "⊤ sent from a node without ⊤ (no rule active)".into(),
                    Some(format!("sender: {}", self.node_words(src))),
                )
            };
        if self.seeds_on() {
            let st = self.stop_top.as_ref().unwrap();
            let named = st
                .topvals
                .get(&src)
                .filter(|_| src_ok)
                .map(|(w, l, p)| (src, *l, *p, w.clone()));
            let pos = named.as_ref().map_or_else(|| st.cur_pos(), |v| v.2);
            let why = named.as_ref().map_or(rule_name.as_str(), |v| v.3.as_str());
            let why = why.to_string();
            self.seed_made(
                n,
                class == 1,
                named.map(|v| (v.0, v.1)),
                &why,
                rule_any,
                pos,
                at,
            );
        }
        let s = self.stop_top.as_mut().unwrap();
        #[cfg(test)]
        if let Some(f) = s.flow.as_mut() {
            let what = match &trigger {
                Some(t) => format!("{rule_name} ({t})"),
                None => rule_name,
            };
            f.push(FlowArrival {
                class,
                node: n,
                rule: rule_any,
                what,
                at,
            });
            return;
        }
        if s.class & class == 0 {
            return;
        }
        s.seen += 1;
        if s.seen <= s.skip {
            return;
        }
        s.done = true;
        let capture = s.capture;
        let mut b = String::new();
        let cl = if class == 1 {
            "S (seed)"
        } else {
            "A (amplifier)"
        };
        b.push_str(&format!(
            "TOP CREATED #{} class={cl}\n  rule:    {rule_name}\n  solver:  {}:{}\n",
            self.stop_top.as_ref().unwrap().seen,
            at.file(),
            at.line()
        ));
        b.push_str(&format!("  value:   {}\n", self.node_words(n)));
        // The operation that made the value: a named unknown value's own
        // position, else the running rule's, else what runs (generation).
        let st = self.stop_top.as_ref().unwrap();
        let op_pos = match st.topvals.get(&src).filter(|_| src_ok) {
            Some(&(_, _, p)) => p,
            None => st.cur_pos(),
        };
        let what = match rule_any {
            Some((rn, c)) => format!("rule {} on node {rn}", c.kind_name()),
            None => "the operation".into(),
        };
        self.push_op_where(&mut b, op_pos, &what);
        self.push_via(&mut b, n);
        if let Some(t) = trigger {
            b.push_str(&format!("  cause:   {t}\n"));
        }
        // The node(s) the rule was applied to, each with its own origin.
        let mut inputs: Vec<NodeId> = Vec::new();
        if src_ok {
            inputs.push(src);
        }
        if let Some((_, _, sink)) = esc {
            if sink != NO_NODE && !inputs.contains(&sink) {
                inputs.push(sink);
            }
        }
        if let Some((rn, _)) = rule_any {
            if rn != NO_NODE && (rn as usize) < self.nodes.len() && !inputs.contains(&rn) {
                inputs.insert(0, rn);
            }
        }
        if inputs.is_empty() {
            b.push_str("  input:   none (the rule adds ⊤ directly, no node is read)\n");
        }
        let first = inputs.first().copied();
        for i in inputs {
            b.push_str(&format!("  input:   {}\n", self.input_words(i)));
        }
        if let Some(i) = first {
            self.push_fed_by(&mut b, i);
        }
        if let Some((rn, c)) = rule_any {
            b.push_str(&format!("  context: constraint {:?} on node {rn}\n", c));
        }
        let st = self.stop_top.as_ref().unwrap();
        for &(c, t) in st.natives.iter().rev() {
            b.push_str(&format!("  native:  call #{c} of {}\n", self.tok_name(t)));
        }
        if let Some((t, r)) = st.hand {
            b.push_str(&format!(
                "  hands:   {} ({})\n",
                self.tok_name(t),
                self.reason_text(r)
            ));
        }
        self.finish_block(b, capture);
    }

    fn finish_block(&self, b: String, capture: bool) {
        if capture {
            CAPTURE.with_borrow_mut(|c| {
                if let Some(v) = c.as_mut() {
                    v.push(b);
                }
            });
            return;
        }
        if let Some(s) = self.stop_top.as_ref() {
            let mut v: Vec<_> = s
                .nopos
                .iter()
                .map(|(&(l, kd, c), &k)| (kd == "edge", k, l.file(), l.line(), kd, c))
                .collect();
            v.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(b.1.cmp(&a.1))
                    .then(a.2.cmp(b.2))
                    .then(a.3.cmp(&b.3))
                    .then(a.5.cmp(b.5))
            });
            let (mut ops, mut edges, mut inh) = (0u64, 0u64, 0u64);
            for (e, k, f, l, kd, c) in v {
                if kd.ends_with("-inherited") {
                    inh += k;
                    eprintln!("TOPSTOP nopos-inh {kd} {f}:{l} {c} {k}");
                } else if e {
                    edges += k;
                    eprintln!("TOPSTOP nopos-edge {f}:{l} {c} {k}");
                } else {
                    ops += k;
                    eprintln!("TOPSTOP nopos-op {kd} {f}:{l} {c} {k}");
                }
            }
            let mut g: Vec<_> = s.gen_gap.iter().map(|(&k, &n)| (n, k)).collect();
            g.sort_by(|a, b| b.cmp(a));
            for (n, k) in g {
                eprintln!("TOPSTOP nopos-hir {k} {n}");
            }
            let mut g: Vec<_> = s.self_gap.iter().map(|(&k, &n)| (n, k)).collect();
            g.sort_by(|a, b| b.cmp(a));
            for (n, k) in g {
                eprintln!("TOPSTOP nopos-self {k} {n}");
            }
            eprintln!(
                "TOPSTOP nopos-ops total {ops} (root operations that can stop); inherited {inh} (inside a rule without a position); nopos-edges total {edges}; edges with a position {}; shared operations {}",
                s.edge_pos.len(),
                s.shared.len()
            );
        }
        eprint!("{b}");
        std::process::exit(86);
    }

    fn reason_text(&self, r: u32) -> String {
        self.reasons
            .get(r as usize)
            .map(|s| s.replace(['\n', '\r'], " "))
            .unwrap_or_else(|| format!("reason #{r}"))
    }

    /// The program position of a node: its own (generation), else its
    /// function's first position.
    fn node_program_pos(&self, n: NodeId) -> (u32, u32) {
        let Some(s) = self.stop_top.as_ref() else {
            return NOPOS;
        };
        let f = self
            .node_fn
            .get(n as usize)
            .copied()
            .unwrap_or(crate::model::NO_FN);
        if f != crate::model::NO_FN {
            let fi = &self.funcs[f as usize];
            if fi.this == n || fi.ret == n {
                if let Some(&p) = s.fn_pos.get(&(f as u32)) {
                    return p;
                }
            }
        }
        if let Some((t, _)) = self.fields.iter().find(|&(_, &v)| v == n).map(|(k, _)| *k) {
            if let crate::model::TokKind::Func(f, _) = self.toks[t as usize] {
                if let Some(&p) = s.fn_pos.get(&(f as u32)) {
                    return p;
                }
            }
        }
        s.node_pos.get(n as usize).copied().unwrap_or(NOPOS)
    }

    /// The rule applications that made node `n` (`via:`).
    fn push_via(&self, b: &mut String, n: NodeId) {
        let (_, steps) = self.program_origin(n);
        let k = steps.len();
        for (i, st) in steps.into_iter().enumerate() {
            let all = std::env::var_os("PERRY_TOPSTOP_VIAHOLD").is_some();
            if !all && i == 3 && k > 4 {
                b.push_str(&format!("  via:     ... {} more steps\n", k - 4));
            }
            if all || i < 3 || i + 1 == k {
                b.push_str(&format!("  via:     {st}\n"));
            }
        }
    }

    /// The program position of `n`, recorded when it was made, and the rule
    /// applications that made it (`via:`), back to a node of generation.
    pub(crate) fn program_origin(&self, n: NodeId) -> ((u32, u32), Vec<String>) {
        let mut steps = Vec::new();
        let Some(s) = self.stop_top.as_ref() else {
            return (NOPOS, steps);
        };
        let p = self.node_program_pos(n);
        let mut cur = n;
        for _ in 0..256 {
            let Some(&(from, c)) = s.node_from.get(cur as usize) else {
                break;
            };
            if from == NO_NODE || from == cur || from as usize >= self.nodes.len() {
                break;
            }
            let r = match c {
                Some(c) => format!("rule {}", c.kind_name()),
                None => "the sender".into(),
            };
            steps.push(format!(
                "node {cur} `{}` was made by the solver applying {r} on node {from} `{}`",
                self.labels[cur as usize], self.labels[from as usize]
            ));
            if std::env::var_os("PERRY_TOPSTOP_VIAHOLD").is_some()
                && cur > 0
                && self.labels[cur as usize - 1] == "implicit-recv"
            {
                let r = cur - 1;
                let ts = self.nodes[r as usize].pts.to_sorted();
                let w: Vec<String> = ts.iter().take(3).map(|&t| self.tok_words(t)).collect();
                let lst = steps.pop().unwrap();
                steps.push(format!(
                    "{lst} [recv {r} holds {} toks: {}]",
                    ts.len(),
                    w.join("; ")
                ));
            }
            cur = from;
        }
        (p, steps)
    }

    /// An input node: what it is, its program origin, what it holds.
    fn input_words(&self, n: NodeId) -> String {
        if n == NO_NODE || n as usize >= self.nodes.len() {
            return "(none)".into();
        }
        let label = self.labels[n as usize];
        let (p, steps) = self.program_origin(n);
        let toks = self.nodes[n as usize].pts.to_sorted();
        let mut held: Vec<String> = toks.iter().take(6).map(|&t| self.tok_words(t)).collect();
        if toks.len() > 6 {
            held.push(format!("{} more", toks.len() - 6));
        }
        let prim = self.nodes[n as usize].prim;
        let chain = self.top_chain(n);
        format!(
            "node {n} `{label}` ({}), from {}{}; holds [{}]{}{chain}",
            self.node_words_short(n),
            self.pos_text(p),
            if steps.is_empty() {
                String::new()
            } else {
                format!(
                    " (made by the solver, {} steps from a program node)",
                    steps.len()
                )
            },
            held.join("; "),
            if prim != 0 {
                format!(" + primitives {prim:#x}")
            } else {
                String::new()
            }
        )
    }

    /// `PERRY_TOPSTOP_TOPFROM=1`: where the ⊤ node `n` holds came from, one
    /// line per first arrival back to the node it entered without a ⊤
    /// sender (the seed: its rule, reason and solver line).
    fn top_chain(&self, n: NodeId) -> String {
        let Some(s) = self.stop_top.as_ref().filter(|s| s.topfrom) else {
            return String::new();
        };
        let mut out = String::new();
        let mut cur = n;
        let mut seen = std::collections::HashSet::new();
        while seen.insert(cur) && seen.len() < 400 {
            let Some((src, why, rule, at, o)) = s.top_from.get(&cur) else {
                out += &format!("\n    top-from: node {cur}: no recorded arrival");
                break;
            };
            let (src, why, rule, at) = (*src, *why, *rule, *at);
            let p = self.node_program_pos(cur);
            let w = if why != u32::MAX {
                self.reason_text(why)
            } else {
                String::new()
            };
            let r = rule.map_or(String::new(), |(rn, c)| {
                format!(" rule {} on {rn}", c.kind_name())
            });
            out += &format!(
                "\n    top-from: node {cur} `{}` at {} <- {}{r} [{w}]{o} ({}:{})",
                self.labels[cur as usize],
                self.pos_text(p),
                if src == NO_NODE {
                    "NO_NODE".to_string()
                } else {
                    format!(
                        "{src} `{}`",
                        self.labels.get(src as usize).copied().unwrap_or("?")
                    )
                },
                at.file(),
                at.line()
            );
            let src_top = src != NO_NODE
                && (src as usize) < self.nodes.len()
                && self.nodes[src as usize].pts.contains_tok(TOP);
            if !src_top {
                break;
            }
            cur = src;
        }
        out
    }

    fn node_words_short(&self, n: NodeId) -> String {
        let w = self.node_words(n);
        match w.find(", holds [") {
            Some(i) => w[..i].to_string(),
            None => w,
        }
    }

    /// A token in words: class X, function Y at file:line, builtin Z.
    pub(crate) fn tok_words(&self, t: Tok) -> String {
        use crate::model::TokKind as K;
        match &self.toks[t as usize] {
            K::Top => "⊤ (unknown)".into(),
            K::Func(f, _) => {
                let p = self
                    .stop_top
                    .as_ref()
                    .and_then(|s| s.fn_pos.get(f).copied())
                    .unwrap_or(NOPOS);
                format!(
                    "function `{}` at {}",
                    self.funcs[*f as usize].name,
                    self.pos_text(p)
                )
            }
            K::ClassObj(tm) => format!("class {}", self.tmpls[*tm as usize].display),
            K::Proto(tm) => format!("prototype of class {}", self.tmpls[*tm as usize].display),
            K::Obj(tm, _) if self.param_marker.contains_key(&t) => {
                let (f, i) = self.param_marker[&t];
                format!(
                    "marker {} (parameter #{} of `{}`)",
                    self.tmpls[*tm as usize].display,
                    i + 1,
                    self.funcs[f as usize].name
                )
            }
            K::Obj(tm, _) => format!("object {}", self.tmpls[*tm as usize].display),
            K::Builtin(b) => format!("builtin {b:?}"),
            K::BuiltinFn(_) => format!(
                "builtin function {}",
                self.tok_name(t).trim_start_matches("builtin-fn:")
            ),
            K::ObjectProto => "Object.prototype".into(),
            _ => self.tok_name(t),
        }
    }

    /// Class M: a marker that reads as ⊤ is made (`what`: the rule), or a
    /// token is marked escaped so that beside ⊤ it is that ⊤.
    pub(crate) fn top_marker_created(
        &mut self,
        t: Tok,
        what: &str,
        at: &'static Location<'static>,
    ) {
        if self.seeds_on() {
            self.seed_marker(t, what, at);
        }
        let Some(s) = self.stop_top.as_mut() else {
            return;
        };
        #[cfg(test)]
        if let Some(f) = s.flow.as_mut() {
            let rule = s.rule;
            f.push(FlowArrival {
                class: 4,
                node: NO_NODE,
                rule,
                what: what.to_string(),
                at,
            });
            return;
        }
        if s.done || s.class & 4 == 0 {
            return;
        }
        s.seen += 1;
        if s.seen <= s.skip {
            return;
        }
        s.done = true;
        let (seen, capture, rule, esc) = (s.seen, s.capture, s.rule, s.esc.last().copied());
        let mut b = format!(
            "TOP CREATED #{seen} class=M (marker that reads as ⊤)\n  rule:    {what}\n  solver:  {}:{}\n  value:   token {t}: {}\n",
            at.file(),
            at.line(),
            self.tok_words(t)
        );
        // Where: a parameter marker's function; else the node the running
        // rule (or the escape in progress) works on.
        if let Some(&(f, i)) = self.param_marker.get(&t) {
            let pn = self.funcs[f as usize]
                .params
                .get(i as usize)
                .copied()
                .unwrap_or(NO_NODE);
            let p = self
                .stop_top
                .as_ref()
                .unwrap()
                .node_pos
                .get(pn as usize)
                .copied()
                .unwrap_or(NOPOS);
            b.push_str(&format!(
                "  param:   {} (the parameter's declaration)\n",
                self.pos_text(p)
            ));
        }
        let mut inputs: Vec<NodeId> = Vec::new();
        if let Some((rn, _)) = rule {
            inputs.push(rn);
        }
        if let Some((et, r, sink)) = esc {
            b.push_str(&format!(
                "  cause:   escape of {} into unknown code: {}\n",
                self.tok_words(et),
                self.reason_text(r)
            ));
            if sink != NO_NODE && !inputs.contains(&sink) {
                inputs.push(sink);
            }
        }
        if inputs.is_empty()
            && self.cur_src != NO_NODE
            && (self.cur_src as usize) < self.nodes.len()
        {
            inputs.push(self.cur_src);
        }
        let mut op_pos = self.stop_top.as_ref().unwrap().cur_pos();
        // A sink rule on a node the solver made once for the whole program
        // (ESCRAISE, made at generation) has no position of its own: the
        // value entered it at the copy edge that brought it in.
        if let (NOPOS, Some((rn, Cons::TopSink { .. }))) = (op_pos, rule) {
            op_pos = self.sink_entry_pos(rn, t);
        }
        let what = match rule {
            Some((rn, c)) => format!("rule {} on node {rn}", c.kind_name()),
            None => "the operation".into(),
        };
        self.push_op_where(&mut b, op_pos, &what);
        for i in inputs {
            b.push_str(&format!("  input:   {}\n", self.input_words(i)));
        }
        if let Some((rn, c)) = rule {
            b.push_str(&format!("  context: constraint {:?} on node {rn}\n", c));
        }
        self.finish_block(b, capture);
    }

    /// The program position at which token `t` entered sink node `n`: the
    /// nearest copy edge on a path of nodes holding `t` into `n` that has a
    /// position, or a node on it that has one (walked back breadth first).
    fn sink_entry_pos(&self, n: NodeId, t: Tok) -> (u32, u32) {
        let Some(s) = self.stop_top.as_ref() else {
            return NOPOS;
        };
        let mut preds: FxHashMap<NodeId, Vec<NodeId>> = FxHashMap::default();
        for (a, nd) in self.nodes.iter().enumerate() {
            if nd.pts.contains_tok(t) {
                for &b in nd.succ.iter() {
                    preds.entry(b).or_default().push(a as NodeId);
                }
            }
        }
        let mut seen: crate::pts::FxHashSet<NodeId> = Default::default();
        let mut q = std::collections::VecDeque::from([n]);
        seen.insert(n);
        while let Some(b) = q.pop_front() {
            for &a in preds.get(&b).map_or(&[][..], |v| &v[..]) {
                let p = s
                    .edge_pos
                    .get(&(a, b))
                    .copied()
                    .unwrap_or(NOPOS);
                if p != NOPOS {
                    return p;
                }
                let p = self.node_program_pos(a);
                if p != NOPOS {
                    return p;
                }
                if seen.insert(a) {
                    q.push_back(a);
                }
            }
        }
        NOPOS
    }

    pub(crate) fn pos_text(&self, p: (u32, u32)) -> String {
        let Some(s) = self.stop_top.as_ref() else {
            return "?".into();
        };
        if p == NOPOS {
            return "(no program position recorded)".into();
        }
        if p.0 == SHARED {
            return format!("shared operation #{}: {}", p.1, s.shared[p.1 as usize].0);
        }
        let path = s
            .paths
            .get(p.0 as usize)
            .cloned()
            .unwrap_or_else(|| format!("module#{}", p.0));
        if let Some((text, prefix)) = s.wrapped.get(&p.0) {
            return match locate(text.as_bytes(), p.1 as usize) {
                (line, col, _) if line > *prefix as usize => {
                    format!("{path}:{}:{col}", line - *prefix as usize)
                }
                _ => format!("{path} (CJS wrapper preamble)"),
            };
        }
        match std::fs::read(&path) {
            Ok(src) => {
                let (line, col, _) = locate(&src, p.1 as usize);
                format!("{path}:{line}:{col}")
            }
            Err(_) => format!("{path} @byte {}", p.1),
        }
    }

    pub(crate) fn source_line(&self, p: (u32, u32)) -> Option<String> {
        let s = self.stop_top.as_ref()?;
        if p == NOPOS || p.0 == SHARED {
            return None;
        }
        let read;
        let src: &[u8] = match s.wrapped.get(&p.0) {
            Some((text, _)) => text.as_bytes(),
            None => {
                read = std::fs::read(s.paths.get(p.0 as usize)?).ok()?;
                &read
            }
        };
        let o = (p.1 as usize).min(src.len());
        let ls = src[..o]
            .iter()
            .rposition(|&c| c == b'\n')
            .map_or(0, |i| i + 1);
        let le = src[o..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(src.len(), |i| o + i);
        let t = String::from_utf8_lossy(&src[ls..le]).trim().to_string();
        Some(t.chars().take(160).collect())
    }

    /// What a node is for, in words.
    pub(crate) fn node_words(&self, n: NodeId) -> String {
        if n == NO_NODE || n as usize >= self.nodes.len() {
            return "(none)".into();
        }
        let label = self.labels[n as usize];
        let f = self
            .node_fn
            .get(n as usize)
            .copied()
            .unwrap_or(crate::model::NO_FN);
        let fname = |f: crate::model::FnIdx| {
            let fi = &self.funcs[f as usize];
            let m = self
                .stop_top
                .as_ref()
                .and_then(|s| s.paths.get(fi.module as usize).cloned())
                .unwrap_or_default();
            format!("`{}` ({})", fi.name, m)
        };
        for (fi_idx, fi) in self.funcs.iter().enumerate() {
            if let Some(i) = fi.params.iter().position(|&p| p == n) {
                return format!("parameter #{} of function {}", i + 1, fname(fi_idx as _));
            }
            if fi.this == n {
                return format!("`this` of function {}", fname(fi_idx as _));
            }
            if fi.ret == n {
                return format!("return value of function {}", fname(fi_idx as _));
            }
            if fi.args_all == n {
                return format!("`arguments` of function {}", fname(fi_idx as _));
            }
        }
        if let Some(c) = self.calls.iter().position(|c| c.ret == n) {
            let site = &self.calls[c];
            return format!(
                "result of call #{c} (args {}){}",
                site.args.len(),
                if f != crate::model::NO_FN {
                    format!(" in function {}", fname(f))
                } else {
                    String::new()
                }
            );
        }
        if let Some(c) = self.calls.iter().position(|c| c.region == n) {
            return format!("what call #{c} may throw (its throw region)");
        }
        if let Some((t, a)) = self.fields.iter().find(|&(_, &v)| v == n).map(|(k, _)| *k) {
            return format!("field `{}` of {}", self.atoms[a as usize], self.tok_name(t));
        }
        let pts: Vec<String> = self.nodes[n as usize]
            .pts
            .to_sorted()
            .into_iter()
            .take(4)
            .map(|t| self.tok_name(t))
            .collect();
        format!(
            "node {n} label `{label}`{}, holds [{}]",
            if f != crate::model::NO_FN {
                format!(" in function {}", fname(f))
            } else {
                String::new()
            },
            pts.join(", ")
        )
    }
}

#[cfg(test)]
mod pos_tests {
    use super::*;

    fn model(wrapped: Option<(&str, u32)>, paths: Vec<String>) -> crate::model::Model {
        let mut m = crate::model::Model::default();
        let mut s = StopTop {
            paths,
            ..Default::default()
        };
        if let Some((t, n)) = wrapped {
            s.wrapped.insert(0, (t.to_string(), n));
        }
        s.node_pos = vec![NOPOS, NOPOS];
        m.stop_top = Some(Box::new(s));
        m
    }

    /// (a) A CJS module is parsed wrapped: a position in wrapped text names
    /// the file's line (prefix lines deducted), not the wrapped line, and not
    /// the end of the file when the offset is past the file's length.
    #[test]
    fn pos_text_cjs_wrapped_names_file_line() {
        let prefix = "(function(exports, require, module){\n\n";
        let body = "var a = 1;\nfunction f() {\n  return g(a);\n}\n";
        let wrapped = format!("{prefix}{body}");
        let off = wrapped.find("g(a)").unwrap() as u32;
        // The offset is past the end of the unwrapped file.
        assert!(off as usize > body.len() - 4);
        let m = model(Some((&wrapped, 2)), vec!["/nonexistent/x.js".into()]);
        assert_eq!(m.pos_text((0, off)), "/nonexistent/x.js:3:10");
        // A position inside the wrapper itself has no file line.
        assert!(m.pos_text((0, 3)).contains("wrapper preamble"));
    }

    /// (b) A node generation recorded at an expression reports that
    /// expression's line:col, and an unwrapped file maps directly.
    #[test]
    fn pos_text_node_names_its_expression() {
        let dir = std::env::temp_dir().join(format!("posfix1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("m.js");
        std::fs::write(&f, "x();\nfoo(\n  bar());\n").unwrap();
        let src = std::fs::read_to_string(&f).unwrap();
        let mut m = model(None, vec![f.to_string_lossy().into_owned()]);
        let at = src.find("bar()").unwrap() as u32;
        m.stop_top.as_mut().unwrap().node_pos[1] = (0, at);
        assert_eq!(
            m.pos_text(m.node_program_pos(1)),
            format!("{}:3:3", f.display())
        );
        assert_eq!(m.source_line((0, at)).as_deref(), Some("bar());"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
