//! A node owns its attached constraints. A delayed declaration additionally
//! owns the invocation needed to install its body on the first matching value.
//!
//! The rules attached to a node are a set (`find`, `insert`): the node owns
//! that set, as it owns its successors (`SuccList::Hub`). A short list is
//! its own set; a long one also carries the positions of its members,
//! open-addressed by the rule's hash. The list keeps attach order, and the
//! solver visits the rules in that order.
//!
//! Rule GUARD-ONCE: a node that holds member guards (`Cons::Guard`) also
//! keeps them apart (`Guards`): per test the guards no pop has fired yet,
//! and the positions of every other entry. A fired guard has made its edge
//! for every run and can only make it again, so a pop walks the other
//! entries and the open guards of the tests its values admit
//! (`solve/guard_once.rs`).
use super::guard::Admit;
use super::Cons;
use crate::builtins::DeclaredArm;
use crate::pts::FxHasher;
use std::hash::{Hash, Hasher};
use std::ops::{Index, IndexMut};

#[derive(Clone, Debug)]
enum Entry {
    /// A member of the node's rule set.
    Rule(Cons),
    Pending(Box<(Cons, DeclaredArm)>),
    /// A rule an inert body attached to a node it does not own (D2,
    /// `Model::foreign_rule`): set aside, it is no member of the set. Only
    /// such a rule is rewritten in place (detached, then restored). Boxed,
    /// as the arms are: `Rule` is then the one variant that holds a `Cons`
    /// by value, and an entry is no larger than its rule.
    Aside(Box<Cons>),
    AsidePending(Box<(Cons, DeclaredArm)>),
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Entry>() == std::mem::size_of::<Cons>());

impl Entry {
    fn rule(&self) -> &Cons {
        match self {
            Self::Rule(c) => c,
            Self::Aside(c) => c,
            Self::Pending(frame) | Self::AsidePending(frame) => &frame.0,
        }
    }

    fn rule_mut(&mut self) -> &mut Cons {
        match self {
            Self::Rule(c) => c,
            Self::Aside(c) => c,
            Self::Pending(frame) | Self::AsidePending(frame) => &mut frame.0,
        }
    }

    fn member(&self) -> Option<&Cons> {
        match self {
            Self::Rule(c) => Some(c),
            Self::Pending(frame) => Some(&frame.0),
            Self::Aside(_) | Self::AsidePending(_) => None,
        }
    }
}

/// A list this long or shorter is searched in place.
const SCAN: usize = 16;
const EMPTY: u32 = u32::MAX;

#[derive(Default, Clone, Debug)]
pub struct NodeConstraints(Rules);

/// Most nodes hold a few rules and nothing beside them.
#[derive(Clone, Debug)]
enum Rules {
    Few(Vec<Entry>),
    Many(Box<Many>),
}

impl Default for Rules {
    fn default() -> Self {
        Rules::Few(Vec::new())
    }
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Rules>() == std::mem::size_of::<Vec<Entry>>());

#[derive(Default, Clone, Debug)]
struct Many {
    list: Vec<Entry>,
    more: More,
}

#[derive(Default, Clone, Debug)]
struct More {
    /// Past `SCAN` entries: the positions of the members in `list`, at
    /// least twice as many slots as entries (a power of two). Empty for a
    /// short list.
    index: Vec<u32>,
    /// From the first member guard on.
    guards: Option<Guards>,
}

/// Rule GUARD-ONCE: the entries of a list that holds member guards.
#[derive(Default, Clone, Debug)]
pub(crate) struct Guards {
    /// The positions of the entries that are no member guard, ascending.
    rest: Vec<u32>,
    /// Per test, in the order the tests first attached.
    tests: Vec<TestGuards>,
}

/// The member guards of one test on one node.
#[derive(Clone, Debug)]
pub(crate) struct TestGuards {
    pub(crate) test: u8,
    /// The positions of the guards no pop has fired, ascending.
    open: Vec<u32>,
    /// The verdict of the test on the node's whole set at the last replay
    /// that could be kept (`Model::guard_learn`).
    pub(crate) seen: Option<GuardSeen>,
}

/// A test's verdict on a node's whole set: the set's size and the node's
/// primitive kinds it was taken on, and what admitted it (`None`: nothing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GuardSeen {
    pub(crate) len: u32,
    pub(crate) prim: u16,
    pub(crate) by: Option<Admit>,
}

impl Guards {
    pub(crate) fn rest(&self) -> &[u32] {
        &self.rest
    }

    pub(crate) fn tests(&self) -> &[TestGuards] {
        &self.tests
    }

    fn of(&mut self, test: u8) -> &mut TestGuards {
        let at = match self.tests.iter().position(|t| t.test == test) {
            Some(at) => at,
            None => {
                // Most nodes guard one test, and there are millions of
                // nodes: grow by one (a `Vec` starts at four entries).
                self.tests.reserve_exact(1);
                self.tests.push(TestGuards {
                    test,
                    open: Vec::new(),
                    seen: None,
                });
                self.tests.len() - 1
            }
        };
        &mut self.tests[at]
    }
}

impl TestGuards {
    pub(crate) fn open(&self) -> &[u32] {
        &self.open
    }
}

fn slot(rule: &Cons, slots: usize) -> usize {
    let mut h = FxHasher::default();
    rule.hash(&mut h);
    (h.finish() >> (64 - slots.trailing_zeros())) as usize
}

fn place(index: &mut [u32], rule: &Cons, at: u32) {
    let mask = index.len() - 1;
    let mut s = slot(rule, index.len());
    while index[s] != EMPTY {
        s = (s + 1) & mask;
    }
    index[s] = at;
}

impl NodeConstraints {
    fn list(&self) -> &Vec<Entry> {
        match &self.0 {
            Rules::Few(list) => list,
            Rules::Many(m) => &m.list,
        }
    }

    fn list_mut(&mut self) -> &mut Vec<Entry> {
        match &mut self.0 {
            Rules::Few(list) => list,
            Rules::Many(m) => &mut m.list,
        }
    }

    fn more(&self) -> Option<&More> {
        match &self.0 {
            Rules::Few(_) => None,
            Rules::Many(m) => Some(&m.more),
        }
    }

    fn guards_mut(&mut self) -> Option<&mut Guards> {
        match &mut self.0 {
            Rules::Few(_) => None,
            Rules::Many(m) => m.more.guards.as_mut(),
        }
    }

    /// The rules with room for what a long or guarded list keeps.
    fn many(&mut self) -> &mut Many {
        if let Rules::Few(list) = &mut self.0 {
            let list = std::mem::take(list);
            self.0 = Rules::Many(Box::new(Many {
                list,
                more: More::default(),
            }));
        }
        match &mut self.0 {
            Rules::Many(m) => m,
            Rules::Few(_) => unreachable!(),
        }
    }

    pub fn len(&self) -> usize {
        self.list().len()
    }

    pub fn is_empty(&self) -> bool {
        self.list().is_empty()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Cons> + ExactSizeIterator {
        self.list().iter().map(Entry::rule)
    }

    /// The position of `rule` when it is a member of the node's set.
    pub(crate) fn find(&self, rule: &Cons) -> Option<u32> {
        let Some(index) = self.more().map(|m| &m.index).filter(|i| !i.is_empty()) else {
            return self
                .list()
                .iter()
                .position(|e| e.member() == Some(rule))
                .map(|i| i as u32);
        };
        let mask = index.len() - 1;
        let mut s = slot(rule, index.len());
        loop {
            let at = index[s];
            if at == EMPTY {
                return None;
            }
            if self.list()[at as usize].member() == Some(rule) {
                return Some(at);
            }
            s = (s + 1) & mask;
        }
    }

    /// Adds `rule`, no member yet (`find`), to the set, at the end of the list.
    pub(crate) fn insert(&mut self, rule: Cons, arm: Option<Box<(Cons, DeclaredArm)>>) {
        self.push(match arm {
            Some(frame) => Entry::Pending(frame),
            None => Entry::Rule(rule),
        });
    }

    /// Appends the set-aside `rule` (`Entry::Aside`): no member of the set.
    pub(crate) fn set_aside(&mut self, rule: Cons, arm: Option<Box<(Cons, DeclaredArm)>>) {
        self.push(match arm {
            Some(frame) => Entry::AsidePending(frame),
            None => Entry::Aside(Box::new(rule)),
        });
    }

    fn push(&mut self, entry: Entry) {
        let list = self.list_mut();
        let at = list.len() as u32;
        // Most nodes hold one or two rules: grow a short list 1, 2, 4 (a
        // `Vec` starts at four entries), a longer one by a quarter: few
        // nodes take another rule once their list is long, and doubling
        // left a third of the storage unused.
        if list.len() == list.capacity() {
            let len = list.len();
            list.reserve_exact(if len < 4 { len.max(1) } else { len / 4 + 1 });
        }
        list.push(entry);
        let len = list.len();
        let slots = self.more().map_or(0, |m| m.index.len());
        let grow = match slots {
            0 => len > SCAN,
            _ => len * 2 > slots,
        };
        if grow {
            let mut index = vec![EMPTY; (len * 2).next_power_of_two()];
            for (i, e) in self.list().iter().enumerate() {
                if let Some(rule) = e.member() {
                    place(&mut index, rule, i as u32);
                }
            }
            self.many().more.index = index;
        } else if slots != 0 {
            let Many { list, more } = self.many();
            if let Some(rule) = list[at as usize].member() {
                place(&mut more.index, rule, at);
            }
        }
        // Rule GUARD-ONCE: a member guard joins its test's open guards; in
        // a list that holds one, every other entry is of the rest.
        if let Entry::Rule(Cons::Guard { test, .. }) = self.list()[at as usize] {
            let guards = self.many().more.guards.get_or_insert_with(|| Guards {
                rest: (0..at).collect(),
                tests: Vec::new(),
            });
            guards.of(test).open.push(at);
        } else if let Some(guards) = self.guards_mut() {
            guards.rest.push(at);
        }
    }

    /// The list holds a member guard: its guards apart from the rest.
    pub(crate) fn guards(&self) -> Option<&Guards> {
        self.more().and_then(|m| m.guards.as_ref())
    }

    /// A pop fired guards of test group `group`: of its first `upto` open
    /// guards only `kept` stay open.
    pub(crate) fn guards_fired(&mut self, group: usize, upto: usize, kept: &[u32]) {
        let Some(guards) = self.guards_mut() else {
            return;
        };
        let open = &mut guards.tests[group].open;
        open.splice(..upto, kept.iter().copied());
    }

    /// The kept verdict of `test` on this node's whole set.
    pub(crate) fn guard_seen(&self, test: u8) -> Option<GuardSeen> {
        self.guards()?.tests.iter().find(|t| t.test == test)?.seen
    }

    /// Keeps the verdict `seen` of `test`, a test of a member guard here.
    pub(crate) fn set_guard_seen(&mut self, test: u8, seen: GuardSeen) {
        if let Some(guards) = self.guards_mut() {
            if let Some(t) = guards.tests.iter_mut().find(|t| t.test == test) {
                t.seen = Some(seen);
            }
        }
    }

    /// Negative control `guardonce-attach-fired`: the guard at `at` leaves
    /// its test's open guards without a pop having fired it.
    pub(crate) fn guard_close(&mut self, test: u8, at: u32) {
        if let Some(guards) = self.guards_mut() {
            if let Some(t) = guards.tests.iter_mut().find(|t| t.test == test) {
                t.open.retain(|&x| x != at);
            }
        }
    }

    pub(crate) fn take_arm(&mut self, index: u32) -> Option<DeclaredArm> {
        let entry = &mut self.list_mut()[index as usize];
        let rule = *entry.rule();
        let plain = match entry {
            Entry::Rule(_) | Entry::Pending(_) => Entry::Rule(rule),
            Entry::Aside(_) | Entry::AsidePending(_) => Entry::Aside(Box::new(rule)),
        };
        match std::mem::replace(entry, plain) {
            Entry::Pending(frame) | Entry::AsidePending(frame) => Some(frame.1),
            Entry::Rule(_) | Entry::Aside(_) => None,
        }
    }
}

impl Index<usize> for NodeConstraints {
    type Output = Cons;

    fn index(&self, index: usize) -> &Cons {
        self.list()[index].rule()
    }
}

impl IndexMut<usize> for NodeConstraints {
    /// Only a set-aside rule is rewritten: a member's position in the
    /// index is keyed by its rule.
    fn index_mut(&mut self, index: usize) -> &mut Cons {
        let entry = &mut self.list_mut()[index];
        debug_assert!(entry.member().is_none(), "a member rule is never rewritten");
        entry.rule_mut()
    }
}
