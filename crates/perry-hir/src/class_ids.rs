//! Who gives a compile's classes their ids.
//!
//! A program numbers its classes in one sequence: every module's classes,
//! the copies the transforms make and the specializations all take their id
//! here, so no two classes of a program share one.
//!
//! Two numberings exist. The *sequential* one counts up in the order the
//! classes are met, so a new class moves the id of every class after it. The
//! *named* one makes the id a function of the class's own name: a class keeps
//! its id when classes, imports or modules are added elsewhere, and the
//! objects of the modules that name it stay valid.
//!
//! The runtime indexes tables by class id, so named ids stay in a band below
//! `2^16`. The driver walks a program twice. The first walk places each class
//! as it is met and notes its key. [`ClassIds::plan`] places those keys anew:
//! sorted, so that the result depends on the set of keys and not on the walk's
//! order. The second walk looks its classes up. A class only the second walk
//! makes takes the first free slot after its own.
//!
//! Both walks number in the widest band, whatever the size of the program. So
//! a class has one id in both unless its slot is taken, and the modules that
//! name it come out of both the same: a `perry dev` session holds them once.
//!
//! A program of one module has no second walk, so the first one numbers the
//! classes of the entry module in sequence.
//!
//! What a piece of work took ([`ClassIds::taken_since`]) can be asked for
//! again: [`ClassIds::gives_again`] tells whether the same classes would get
//! the same ids now, [`ClassIds::take_again`] takes them.

use crate::ClassId;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard};

/// Named ids are below this; ids past a full band count up from it.
const BAND_LIMIT: u32 = 1 << 16;

/// Every class id is below this. The runtime names a class's prototype
/// object by a holder id it derives from the class id, and holder ids exist
/// for the ids below this bound (`perry-runtime`
/// `class_registry::holder_id`).
pub const CLASS_ID_END: ClassId = 1 << 30;

/// `id`, about to be given to a class: the one test every numbering passes
/// its ids through, so none hands out an id at or past [`CLASS_ID_END`].
#[track_caller]
fn assigned(id: ClassId) -> ClassId {
    assert!(
        id < CLASS_ID_END,
        "class id {id} is not below the bound {CLASS_ID_END}: a program's class ids, \
         a native class image's included, end below it"
    );
    id
}

/// The key of the `nth` class named `name` that `module` makes.
fn key_of(module: &str, name: &str, nth: u32) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let nth = nth.to_le_bytes();
    // The lengths keep `("ab", "c")` and `("a", "bc")` apart.
    let module_len = (module.len() as u64).to_le_bytes();
    for bytes in [&module_len[..], module.as_bytes(), name.as_bytes(), &nth] {
        for byte in bytes {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    // The home slot is the low bits; make every input bit reach them.
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^ (h >> 33)
}

/// The slots of a band and the classes planned for them.
struct Band {
    /// Slot 0 is taken from the start: id 0 means "no class".
    used: Vec<bool>,
    planned: HashMap<u64, ClassId>,
    /// How many slots are free.
    free: u32,
    /// The next id once the band is full.
    overflow: ClassId,
}

impl Band {
    fn plan(mut keys: Vec<u64>, size: u32) -> Self {
        assert!(size.is_power_of_two() && size <= BAND_LIMIT);
        let mut used = vec![false; size as usize];
        used[0] = true;
        let mut band = Self {
            used,
            planned: HashMap::with_capacity(keys.len()),
            free: size - 1,
            overflow: BAND_LIMIT,
        };
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            let id = band.place(key);
            band.planned.insert(key, id);
        }
        band
    }

    /// The first free slot from `home` on, now taken.
    fn place(&mut self, home: u64) -> ClassId {
        if self.free == 0 {
            let id = self.overflow;
            self.overflow = id.checked_add(1).expect("class identity overflow");
            return id;
        }
        let mask = self.used.len() - 1;
        let mut slot = home as usize & mask;
        while self.used[slot] {
            slot = (slot + 1) & mask;
        }
        self.used[slot] = true;
        self.free -= 1;
        slot as ClassId
    }

    /// Undo the last [`Self::place`], which gave `id`.
    fn unplace(&mut self, id: ClassId) {
        if id >= BAND_LIMIT {
            self.overflow = id;
        } else {
            self.used[id as usize] = false;
            self.free += 1;
        }
    }
}

/// The module whose classes a first walk numbers in sequence.
struct Entry {
    module: String,
    /// The slot its next class asks for.
    next: ClassId,
}

struct Named {
    band: Band,
    /// `Some` in the walk before [`ClassIds::plan`].
    entry: Option<Entry>,
    /// How many classes of one name a module made so far.
    counts: HashMap<(Arc<str>, Arc<str>), u32>,
    given: Vec<Given>,
}

/// A class a named numbering numbered.
struct Given {
    class: NamedClass,
    key: u64,
    origin: Origin,
}

#[derive(Clone, Copy)]
enum Origin {
    Plan,
    /// The first free slot after its own.
    Free,
    /// The entry module's sequence.
    Entry,
}

impl Named {
    fn new(band: Band, entry: Option<Entry>) -> Self {
        Self {
            band,
            entry,
            counts: HashMap::new(),
            given: Vec::new(),
        }
    }

    fn fresh(&mut self, module: Arc<str>, name: Arc<str>) -> ClassId {
        let count = self
            .counts
            .entry((module.clone(), name.clone()))
            .or_insert(0);
        let key = key_of(&module, &name, *count);
        *count += 1;
        let entry = self.entry.as_mut().filter(|entry| *entry.module == *module);
        let (id, origin) = if let Some(id) = self.band.planned.remove(&key) {
            (id, Origin::Plan)
        } else if let Some(entry) = entry {
            let id = self.band.place(entry.next.into());
            entry.next = id.checked_add(1).expect("class identity overflow");
            (id, Origin::Entry)
        } else {
            (self.band.place(key), Origin::Free)
        };
        let id = assigned(id);
        self.given.push(Given {
            class: NamedClass { module, name, id },
            key,
            origin,
        });
        id
    }

    /// Take back what was given after the first `mark`, the last one first:
    /// the numbering is again as it was then.
    fn take_back(&mut self, mark: usize) {
        while self.given.len() > mark {
            let Some(Given { class, key, origin }) = self.given.pop() else {
                return;
            };
            let NamedClass { module, name, id } = class;
            if let Some(count) = self.counts.get_mut(&(module, name)) {
                *count -= 1;
            }
            match origin {
                Origin::Plan => {
                    self.band.planned.insert(key, id);
                    continue;
                }
                Origin::Free => {}
                Origin::Entry => {
                    if let Some(entry) = &mut self.entry {
                        entry.next = id;
                    }
                }
            }
            self.band.unplace(id);
        }
    }

    fn take_again(&mut self, classes: &[NamedClass]) {
        for class in classes {
            self.fresh(class.module.clone(), class.name.clone());
        }
    }

    fn taken_since(&self, mark: usize) -> impl Iterator<Item = &NamedClass> {
        self.given[mark..].iter().map(|given| &given.class)
    }
}

enum Numbering {
    Sequential {
        /// The next id.
        next: ClassId,
        /// The ids given out, in order.
        given: Vec<ClassId>,
    },
    Named(Named),
}

/// A class and the id a named numbering gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedClass {
    module: Arc<str>,
    name: Arc<str>,
    id: ClassId,
}

/// What a piece of work took from a numbering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TakenClassIds {
    /// From a sequential numbering: the ids, from the first it could take.
    Sequential(Range<ClassId>),
    /// Origin a named one: the classes, in order.
    Named(Vec<NamedClass>),
}

/// A program's class ids. A clone is a handle to the same numbering.
#[derive(Clone)]
pub struct ClassIds(Arc<Mutex<Numbering>>);

impl ClassIds {
    fn new(numbering: Numbering) -> Self {
        Self(Arc::new(Mutex::new(numbering)))
    }

    fn numbering(&self) -> MutexGuard<'_, Numbering> {
        self.0.lock().expect("numbering a class does not panic")
    }

    /// Ids from `start` on, in the order the classes are met.
    pub fn sequential(start: ClassId) -> Self {
        Self::new(Numbering::Sequential {
            next: start,
            given: Vec::new(),
        })
    }

    /// The named numbering of the walk before [`Self::plan`]. The classes of
    /// the module named `entry` are numbered in sequence from 1 on.
    pub fn first_walk(entry: &str) -> Self {
        let entry = Entry {
            module: entry.to_owned(),
            next: 1,
        };
        let band = Band::plan(Vec::new(), BAND_LIMIT);
        Self::new(Numbering::Named(Named::new(band, Some(entry))))
    }

    /// The numbering of the second walk, by the names of the classes this one
    /// numbered; `None` unless this is a [`Self::first_walk`]. `band` replaces
    /// the size of the first walk's band.
    pub fn plan(&self, band: Option<u32>) -> Option<Self> {
        let Numbering::Named(first) = &*self.numbering() else {
            return None;
        };
        first.entry.as_ref()?;
        let keys: Vec<u64> = first.given.iter().map(|given| given.key).collect();
        let band = Band::plan(keys, band.unwrap_or(BAND_LIMIT));
        Some(Self::new(Numbering::Named(Named::new(band, None))))
    }

    /// The ids for the classes of the module named `module`.
    pub fn in_module(&self, module: &str) -> ModuleClassIds {
        ModuleClassIds {
            ids: self.clone(),
            module: module.into(),
        }
    }

    /// Let a sequential numbering go on after `last`, the highest id in use.
    pub(crate) fn continue_after(&self, last: ClassId) {
        if let Numbering::Sequential { next, .. } = &mut *self.numbering() {
            *next = last.checked_add(1).expect("class identity overflow");
        }
    }

    /// The id a sequential numbering gives next.
    pub(crate) fn next_sequential(&self) -> ClassId {
        match &*self.numbering() {
            Numbering::Sequential { next, .. } => *next,
            Numbering::Named(_) => unreachable!("a named numbering has no next id"),
        }
    }

    /// Take back the ids given after the first `mark`: the module they were
    /// for is not part of the program.
    pub fn take_back(&self, mark: usize) {
        match &mut *self.numbering() {
            Numbering::Sequential { next, given } => {
                *next = given.get(mark).copied().unwrap_or(*next);
                given.truncate(mark);
            }
            Numbering::Named(named) => named.take_back(mark),
        }
    }

    /// How many ids are given out.
    pub fn given(&self) -> usize {
        match &*self.numbering() {
            Numbering::Sequential { given, .. } => given.len(),
            Numbering::Named(named) => named.given.len(),
        }
    }

    /// The ids given out after the first `mark`.
    pub fn given_since(&self, mark: usize) -> Vec<ClassId> {
        match &*self.numbering() {
            Numbering::Sequential { given, .. } => given[mark..].to_vec(),
            Numbering::Named(named) => named.taken_since(mark).map(|class| class.id).collect(),
        }
    }

    /// What was taken after the first `mark` ids.
    pub fn taken_since(&self, mark: usize) -> TakenClassIds {
        match &*self.numbering() {
            Numbering::Sequential { next, given } => {
                TakenClassIds::Sequential(given.get(mark).copied().unwrap_or(*next)..*next)
            }
            Numbering::Named(named) => {
                TakenClassIds::Named(named.taken_since(mark).cloned().collect())
            }
        }
    }

    /// Would the classes of `then` get the ids they got then?
    pub fn gives_again(&self, then: &TakenClassIds) -> bool {
        match (&mut *self.numbering(), then) {
            // Ids an older build took past the bound are not given again.
            (Numbering::Sequential { next, .. }, TakenClassIds::Sequential(ids)) => {
                ids.is_empty() || (ids.start == *next && ids.end <= CLASS_ID_END)
            }
            (Numbering::Named(named), TakenClassIds::Named(classes)) => {
                if classes.iter().any(|class| class.id >= CLASS_ID_END) {
                    return false;
                }
                let mark = named.given.len();
                named.take_again(classes);
                let same = named.taken_since(mark).eq(classes);
                named.take_back(mark);
                same
            }
            _ => false,
        }
    }

    /// Number the classes of `then` once more.
    pub fn take_again(&self, then: &TakenClassIds) {
        match (&mut *self.numbering(), then) {
            (Numbering::Sequential { next, given }, TakenClassIds::Sequential(ids)) => {
                let count = ids.end - ids.start;
                let end = next.checked_add(count).expect("class identity overflow");
                if count != 0 {
                    assigned(end - 1);
                }
                given.extend(*next..end);
                *next = end;
            }
            (Numbering::Named(named), TakenClassIds::Named(classes)) => named.take_again(classes),
            _ => unreachable!("the settings of a build choose its numbering"),
        }
    }
}

/// [`ClassIds`] for the classes of one module.
#[derive(Clone)]
pub struct ModuleClassIds {
    ids: ClassIds,
    module: Arc<str>,
}

impl ModuleClassIds {
    /// The id of a new class named `name`.
    pub fn fresh(&self, name: &str) -> ClassId {
        match &mut *self.ids.numbering() {
            Numbering::Sequential { next, given } => {
                let id = assigned(*next);
                *next = id + 1;
                given.push(id);
                id
            }
            Numbering::Named(named) => named.fresh(self.module.clone(), name.into()),
        }
    }
}

#[cfg(test)]
#[path = "class_ids_tests.rs"]
mod tests;
