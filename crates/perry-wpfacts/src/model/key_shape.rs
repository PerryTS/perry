//! The shape of a computed key built from literal parts (`o[type + "s"]`,
//! `` o[`${a}:${b}`] ``). `+` with a String operand is a String or a throw
//! (ECMA-262 13.15.3: ToPrimitive, then concatenation; ToString throws for a
//! Symbol), and a template is always a String; HIR desugars a template into
//! the same `+` chain (`lower_tpl`). Such a key is a string that starts with
//! its leading literal, ends with its trailing literal and holds every
//! literal part in order: a glob `p0*p1*...*pn`. It names only members whose
//! name matches (`Model::key_may_name`), the one question every lookup asks.
//!
//! A shape that may spell a Number key (`numeric_key`) is no shape: such a
//! key may be an index, and keeps the any-key path.
//!
//! A call of a module function is the String its body returns: when every
//! `return` of that body has a shape, the key is one of them, or
//! `"undefined"` (a bare `return` or the end of the body); a union of globs.

use super::*;
use perry_hir::{BinaryOp, Expr, Stmt};

/// The spelling prefix of a `Symbol.for(s)` key (`KeyShape::symbol_for`).
pub const SF_PREFIX: &str = "@@__perry_sf_";

/// Rule SYM-ID (DECISIONS 243 (6)): the spelling prefix of the key of the
/// Symbols one `Symbol(desc)` expression creates (`Gen::site_symbol`).
pub const SY_PREFIX: &str = "@@__perry_sy_";

/// Rule KEY-SYM: the spelling of the any-Symbol shape (`any_symbol_shape`),
/// the key of a computed store whose key is a Symbol and nothing else.
pub const SYM_ANY: &str = "@@__perry_sym_any";

fn symbol_glob(parts: &[String]) -> bool {
    matches!(parts, [name] if name == SYM_ANY
        || name.starts_with(crate::builtins::WK_PREFIX)
        || name.starts_with(SF_PREFIX)
        || name.starts_with(SY_PREFIX))
}

/// The key `Symbol.for("nodejs.util.inspect.custom")` (`SF_PREFIX` +
/// its string): the `[util.inspect.custom]` hook's key, which a class
/// method under `INSPECT_CUSTOM_METHOD` also carries.
pub const INSPECT_CUSTOM_SF: &str = "@@__perry_sf_nodejs.util.inspect.custom";

/// A union of globs, each glob's pieces `p0*p1*...*pn` (`""` where a
/// substitution stands first or last); one piece is an exact name. Beside
/// them the free forms (`free`, rule EXCL-KEY): `(E, s)` is every String
/// `X + s` whose part `X` holds no ASCII character of the set `E` (bit c
/// for c), the strings an exclusion entry (`solve::strs::EXCL_MARK`)
/// stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyShape {
    pub globs: Vec<Vec<String>>,
    pub free: Vec<(u128, String)>,
    /// Finite names removed from this shape. Used for Storage item keys and
    /// the part of a computed lookup that passes a nearer own descriptor.
    pub except: Vec<String>,
    /// Rule NUM-ACC: beside them every canonical numeric String, the names
    /// a Number key spells (ECMA-262 7.1.19 ToPropertyKey of a Number is
    /// its ToString, 7.1.12.1 / 6.1.6.1.20: `solve::numeric_key`). The
    /// shape of a walk under a Number key (`Model::number_key_shape`).
    pub numeric: bool,
}

/// Rule EXCL-KEY: is `name` some `X + s` with `X` free of `e`'s ASCII
/// characters? Exact: the part before the suffix is the only freedom.
fn free_admits(e: u128, s: &str, name: &str) -> bool {
    name.strip_suffix(s)
        .is_some_and(|x| x.chars().all(|c| !c.is_ascii() || e >> (c as u32) & 1 == 0))
}

enum Part {
    Lit(String),
    Hole,
}

/// The parts of a String-valued `+` chain; `false` when `e` may be no
/// String (a `+` without a String operand may add Numbers: it is one hole
/// of an enclosing concatenation).
fn str_parts(e: &Expr, out: &mut Vec<Part>) -> bool {
    match e {
        Expr::String(s) => {
            out.push(Part::Lit(s.clone()));
            true
        }
        Expr::TemplateStringCoerce(_) => {
            out.push(Part::Hole);
            true
        }
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => {
            let mut l = Vec::new();
            let mut r = Vec::new();
            let ls = str_parts(left, &mut l);
            let rs = str_parts(right, &mut r);
            if !ls && !rs {
                return false;
            }
            match ls {
                true => out.append(&mut l),
                false => out.push(Part::Hole),
            }
            match rs {
                true => out.append(&mut r),
                false => out.push(Part::Hole),
            }
            true
        }
        _ => false,
    }
}

impl KeyShape {
    /// The shape of key expression `e`: `None` unless it is a String built
    /// with at least one non-empty string-literal part, or a well-known
    /// symbol. `Symbol.iterator` & co. are the `@@__perry_wk_<name>` atoms
    /// (`read_key`), one symbol per name: no String, so the key names that
    /// atom only (never `__proto__`, never a string member).
    pub fn of(e: &Expr) -> Option<KeyShape> {
        if let Expr::WellKnownSymbol(name) = e {
            return Some(KeyShape {
                globs: vec![vec![format!("{}{name}", crate::builtins::WK_PREFIX)]],
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            });
        }
        if let Expr::SymbolFor(k) = e {
            return match k.as_ref() {
                Expr::String(s) => Some(KeyShape::symbol_for(s)),
                _ => None,
            };
        }
        let mut parts = Vec::new();
        if !str_parts(e, &mut parts) {
            return None;
        }
        let mut pieces = vec![String::new()];
        let mut lit = false;
        let mut hole_last = false;
        for p in parts {
            match p {
                Part::Lit(s) => {
                    lit |= !s.is_empty();
                    pieces.last_mut().expect("one piece").push_str(&s);
                    hole_last = false;
                }
                // Adjacent holes are one.
                Part::Hole if hole_last => {}
                Part::Hole => {
                    pieces.push(String::new());
                    hole_last = true;
                }
            }
        }
        lit.then_some(KeyShape {
            globs: vec![pieces],
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        })
    }

    /// The String a call of `f` returns, when `f` is neither async nor a
    /// generator (its call returns a promise or an iterator, an object) and
    /// every `return` of its own body (`for_each_stmt_shallow`: nested
    /// functions return to their own callers) has a shape: one of those
    /// shapes, or `"undefined"` (a bare `return`, or the end of the body;
    /// `undefined` converts to that key). A throw returns no key.
    pub fn of_returns(f: &perry_hir::Function) -> Option<KeyShape> {
        if f.is_async || f.is_generator {
            return None;
        }
        let mut globs = vec![vec!["undefined".to_string()]];
        let mut ok = true;
        perry_hir::tdz_check::for_each_stmt_shallow(&f.body, &mut |s| {
            if let Stmt::Return(r, _) = s {
                match r.as_ref().map(KeyShape::of) {
                    None => {}
                    Some(Some(k)) => globs.extend(k.globs),
                    Some(None) => ok = false,
                }
            }
        });
        globs.sort();
        globs.dedup();
        ok.then_some(KeyShape {
            globs,
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        })
    }

    /// Rule SYMKEY: the key `Symbol.for(s)`, the one registry symbol for
    /// `s` (ECMA-262 20.4.2.2): the exact name `@@__perry_sf_<s>`
    /// (`SF_PREFIX`), beside the well-known symbols' `@@__perry_wk_<name>`.
    /// A symbol, no String: a store under it writes only that symbol-keyed
    /// property (10.1.9 OrdinarySet), which no String name spells
    /// (`Model::key_may_name_str`), a global binding read's among them
    /// (9.1.1.2), while a key of no shape may name it.
    pub fn symbol_for(s: &str) -> KeyShape {
        KeyShape {
            globs: vec![vec![format!("{SF_PREFIX}{s}")]],
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        }
    }

    /// Does a glob of the union match `name`?
    pub fn admits(&self, name: &str) -> bool {
        !self.excludes(name)
            && (self.globs.iter().any(|g| glob_admits(g, name))
                || self.free.iter().any(|(e, s)| free_admits(*e, s, name))
                || (self.numeric && crate::solve::numeric_key(name)))
    }

    fn excludes(&self, name: &str) -> bool {
        self.except
            .binary_search_by(|s| s.as_str().cmp(name))
            .is_ok()
    }

    fn finite(&self) -> bool {
        !self.numeric
            && self.free.is_empty()
            && self.globs.iter().all(|g| g.len() == 1 && g[0] != SYM_ANY)
    }

    fn has_any_symbol(&self) -> bool {
        self.globs.iter().any(|g| g.len() == 1 && g[0] == SYM_ANY)
    }

    fn any_symbol_meets(&self, other: &Self) -> bool {
        self.has_any_symbol()
            && other
                .globs
                .iter()
                .any(|g| symbol_glob(g) && (g[0] == SYM_ANY || !self.excludes(&g[0])))
    }

    /// May one string match both shapes? False only when every pair of
    /// globs is apart: an exact name the other does not admit, or first
    /// pieces (or last pieces) neither of which starts (ends) the other
    /// (rule M3: incompatible known prefixes are never equal, 7.2.13).
    pub fn meets(&self, o: &KeyShape) -> bool {
        // A free form may meet anything (no pairwise test is kept for it).
        if !self.except.is_empty() && o.finite() {
            return o.globs.iter().any(|g| self.admits(&g[0]));
        }
        if !o.except.is_empty() && self.finite() {
            return self.globs.iter().any(|g| o.admits(&g[0]));
        }
        !self.free.is_empty()
            || !o.free.is_empty()
            || (self.numeric && o.may_be_numeric())
            || (o.numeric && self.may_be_numeric())
            || self
                .globs
                .iter()
                .any(|g| o.globs.iter().any(|h| glob_meets(g, h)))
    }

    /// May a string of this shape be a Number key (`numeric_key`)?
    pub(crate) fn may_be_numeric(&self) -> bool {
        // A free form `X + s`: a Number key when `s` holds only characters
        // a Number's text may hold (`X` may be the rest of that text).
        self.numeric
            || self.globs.iter().any(|g| glob_may_be_numeric(g))
            || self.free.iter().any(|(_, s)| {
                s.chars()
                    .all(|c| c.is_ascii_digit() || ".+-eEiInNfFtTyYaA".contains(c))
            })
    }
}

fn glob_meets(g: &[String], h: &[String]) -> bool {
    match (g.len(), h.len()) {
        (1, _) => glob_admits(h, &g[0]),
        (_, 1) => glob_admits(g, &h[0]),
        _ => {
            let (gf, hf) = (&g[0], &h[0]);
            let (gl, hl) = (&g[g.len() - 1], &h[h.len() - 1]);
            (gf.starts_with(hf.as_str()) || hf.starts_with(gf.as_str()))
                && (gl.ends_with(hl.as_str()) || hl.ends_with(gl.as_str()))
        }
    }
}

/// Exact glob match: prefix, suffix, then each middle piece in order
/// (the leftmost occurrence is complete for `*`-only globs).
fn glob_admits(p: &[String], name: &str) -> bool {
    if p.len() == 1 {
        return name == p[0];
    }
    let (first, last) = (&p[0], &p[p.len() - 1]);
    if name.len() < first.len() + last.len()
        || !name.starts_with(first.as_str())
        || !name.ends_with(last.as_str())
    {
        return false;
    }
    let mut mid = &name[first.len()..name.len() - last.len()];
    for piece in &p[1..p.len() - 1] {
        match mid.find(piece.as_str()) {
            Some(i) => mid = &mid[i + piece.len()..],
            None => return false,
        }
    }
    true
}

/// May a string of glob `p` be a Number key? An exact name: `numeric_key`
/// (Rust's f64 syntax, any case of `inf`/`infinity`/`nan`). A glob: a
/// String key reads an element or a numeric key only when it is
/// ToString of a Number (ECMA-262 6.1.6.1.20) or `-0`
/// (CanonicalNumericIndexString, 7.1.21), so its first piece must begin
/// such a string (`may_begin_number_string`), and every piece holds only
/// characters such a string may hold.
fn glob_may_be_numeric(p: &[String]) -> bool {
    if p.len() == 1 {
        return crate::solve::numeric_key(&p[0]);
    }
    may_begin_number_string(&p[0])
        && p.iter().all(|s| {
            s.chars()
                .all(|c| c.is_ascii_digit() || ".+-eEiInNfFtTyYaA".contains(c))
        })
}

/// Does some ToString of a Number (ECMA-262 6.1.6.1.20), or `-0`, begin
/// with `p`? Those strings are `NaN`, and after an optional `-`:
/// `Infinity`, `0`, `0.` digits, `[1-9]` digits, `[1-9]` digits `.`
/// digits ending in `[1-9]`, or one digit, optionally `.` digits ending in
/// `[1-9]`, then `e`, a sign and `[1-9]` digits. Digit counts are not
/// bounded here (a superset in length only).
fn may_begin_number_string(p: &str) -> bool {
    #[derive(Clone, Copy)]
    enum S {
        Start,
        Zero,
        ZeroFrac,
        /// Integer digits; `true`: exactly one.
        Int(bool),
        /// Fraction digits after one integer digit, and the last is no `0`.
        Frac(bool, bool),
        ExpSign,
        ExpFirst,
        ExpDigits,
    }
    if "NaN".starts_with(p) {
        return true;
    }
    let r = p.strip_prefix('-').unwrap_or(p);
    if "Infinity".starts_with(r) {
        return true;
    }
    let mut s = S::Start;
    for c in r.chars() {
        s = match (s, c) {
            (S::Start, '0') => S::Zero,
            (S::Start, '1'..='9') => S::Int(true),
            (S::Zero, '.') => S::ZeroFrac,
            (S::ZeroFrac, '0'..='9') => S::ZeroFrac,
            (S::Int(_), '0'..='9') => S::Int(false),
            (S::Int(one), '.') => S::Frac(one, false),
            (S::Int(true), 'e') | (S::Frac(true, true), 'e') => S::ExpSign,
            (S::Frac(one, _), '0'..='9') => S::Frac(one, c != '0'),
            (S::ExpSign, '+' | '-') => S::ExpFirst,
            (S::ExpFirst, '1'..='9') | (S::ExpDigits, '0'..='9') => S::ExpDigits,
            _ => return false,
        };
    }
    true
}

impl Model {
    /// The shape id of a computed key of shape `s` (0: none, any key).
    pub fn key_shape(&mut self, s: Option<KeyShape>) -> KeyShapeId {
        self.key_shape_census[0] += 1;
        let Some(s) = s.filter(|s| !s.may_be_numeric()) else {
            return 0;
        };
        self.key_shape_census[1] += 1;
        if !s.admits("constructor") {
            self.key_shape_census[2] += 1;
        }
        self.intern_key_shape(s)
    }

    fn intern_key_shape(&mut self, s: KeyShape) -> KeyShapeId {
        if self.key_shapes.is_empty() {
            self.key_shapes.push(KeyShape {
                globs: Vec::new(),
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            });
        }
        if let Some(&id) = self.key_shape_ids.get(&s) {
            return id;
        }
        let id = self.key_shapes.len() as KeyShapeId;
        self.key_shapes.push(s.clone());
        self.key_shape_ids.insert(s, id);
        id
    }

    /// One shape that admits a name when one of `shapes` does (none for no
    /// shape). They have wildcards and free forms only (`entry_key_shape`),
    /// no `except`, which would take names from the others.
    pub(crate) fn union_shapes(&mut self, mut shapes: Vec<KeyShapeId>) -> Option<KeyShapeId> {
        shapes.sort_unstable();
        shapes.dedup();
        if shapes.len() < 2 {
            return shapes.pop();
        }
        let mut u = KeyShape {
            globs: Vec::new(),
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        };
        for s in shapes {
            let k = &self.key_shapes[s as usize];
            debug_assert!(k.except.is_empty() && !k.has_any_symbol());
            u.globs.extend(k.globs.iter().cloned());
            u.free.extend(k.free.iter().cloned());
            u.numeric |= k.numeric;
        }
        u.globs.sort();
        u.globs.dedup();
        u.free.sort();
        u.free.dedup();
        Some(self.intern_key_shape(u))
    }

    /// Every String key but `names` (`KeyShape::except`), interned as
    /// `glob_shape` is: it may spell a Number key.
    pub fn except_shape(&mut self, mut names: Vec<String>) -> KeyShapeId {
        names.sort();
        names.dedup();
        if names.is_empty() {
            return 0;
        }
        self.intern_key_shape(KeyShape {
            globs: vec![vec![String::new(), String::new()]],
            free: Vec::new(),
            except: names,
            numeric: false,
        })
    }

    /// The remaining alternatives after the named descriptors have stopped
    /// a lookup. Preserve symbol, numeric, glob and free-form alternatives.
    pub(crate) fn remaining_keys(&mut self, shape: KeyShapeId, stops: &[Atom]) -> Option<Key> {
        let mut s = if shape == 0 {
            KeyShape {
                globs: vec![vec![String::new(), String::new()], vec![SYM_ANY.to_owned()]],
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            }
        } else {
            self.key_shapes[shape as usize].clone()
        };
        s.except
            .extend(stops.iter().map(|&a| self.atoms[a as usize].clone()));
        s.except.sort();
        s.except.dedup();
        s.globs
            .retain(|g| g.len() != 1 || g[0] == SYM_ANY || !s.except.contains(&g[0]));
        if s.globs.is_empty() && s.free.is_empty() && !s.numeric {
            return None;
        }
        Some(Key::Any(self.intern_key_shape(s)))
    }

    /// All alternatives of a finite computed property key, for operations
    /// whose descriptor or mutation policy differs for each name.
    pub(crate) fn finite_key_names(&self, key: Key) -> Option<Vec<String>> {
        let Key::Any(id) = key else { return None };
        if id == 0 {
            return None;
        }
        let s = &self.key_shapes[id as usize];
        s.finite()
            .then(|| s.globs.iter().map(|g| g[0].clone()).collect())
    }

    /// The shape of glob `glob`, interned as `infix_shape` is: also when it
    /// may spell a Number key (`key_may_name_str` then reads the elements
    /// and numeric keys beside the names it admits).
    pub fn glob_shape(&mut self, glob: Vec<String>) -> KeyShapeId {
        if self.key_shapes.is_empty() {
            self.key_shapes.push(KeyShape {
                globs: Vec::new(),
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            });
        }
        let s = KeyShape {
            globs: vec![glob],
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        };
        if let Some(&id) = self.key_shape_ids.get(&s) {
            return id;
        }
        let id = self.key_shapes.len() as KeyShapeId;
        self.key_shapes.push(s.clone());
        self.key_shape_ids.insert(s, id);
        id
    }

    /// Rule EXCL-KEY: the shape of an exclusion entry `(e, s)`, interned
    /// as `glob_shape` is: also when it may spell a Number key.
    pub fn free_shape(&mut self, e: u128, s: &str) -> KeyShapeId {
        if self.key_shapes.is_empty() {
            self.key_shapes.push(KeyShape {
                globs: Vec::new(),
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            });
        }
        let k = KeyShape {
            globs: Vec::new(),
            free: vec![(e, s.to_string())],
            except: Vec::new(),
            numeric: false,
        };
        if let Some(&id) = self.key_shape_ids.get(&k) {
            return id;
        }
        let id = self.key_shapes.len() as KeyShapeId;
        self.key_shapes.push(k.clone());
        self.key_shape_ids.insert(k, id);
        id
    }

    /// Rule NUM-ACC: the shape of a Number key (`KeyShape::numeric`): it
    /// names only canonical numeric Strings, so an accessor walk under it
    /// runs, on a holder the shape splits (`shape_splits`), only the
    /// accessors defined under such a name or under a computed key
    /// (`STAR_KEY`), as [[Get]]/[[Set]] of that property key does (10.1.8.1
    /// OrdinaryGet, 10.1.9.2 OrdinarySetWithOwnDescriptor). Interned as
    /// `any_string_shape` is.
    pub fn number_key_shape(&mut self) -> KeyShapeId {
        if self.key_shapes.is_empty() {
            self.key_shapes.push(KeyShape {
                globs: Vec::new(),
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            });
        }
        let s = KeyShape {
            globs: Vec::new(),
            free: Vec::new(),
            except: Vec::new(),
            numeric: true,
        };
        if let Some(&id) = self.key_shape_ids.get(&s) {
            return id;
        }
        let id = self.key_shapes.len() as KeyShapeId;
        self.key_shapes.push(s.clone());
        self.key_shape_ids.insert(s, id);
        id
    }

    /// The shape of a key that is any String (the glob `*`): it may spell
    /// every name, a Number key among them, but no symbol.
    pub fn any_string_shape(&mut self) -> KeyShapeId {
        if self.key_shapes.is_empty() {
            self.key_shapes.push(KeyShape {
                globs: Vec::new(),
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            });
        }
        let s = KeyShape {
            globs: vec![vec![String::new(), String::new()]],
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        };
        if let Some(&id) = self.key_shape_ids.get(&s) {
            return id;
        }
        let id = self.key_shapes.len() as KeyShapeId;
        self.key_shapes.push(s.clone());
        self.key_shape_ids.insert(s, id);
        id
    }

    /// Every alternative of this shape is a Symbol (an exact well-known
    /// or registry Symbol, or the whole Symbol domain). Native global
    /// lookups by String name cannot observe stores under such a key.
    pub(crate) fn symbol_only_shape(&self, id: KeyShapeId) -> bool {
        self.key_shapes.get(id as usize).is_some_and(|shape| {
            !shape.globs.is_empty()
                && shape.free.is_empty()
                && !shape.numeric
                && shape.globs.iter().all(|parts| symbol_glob(parts))
        })
    }

    /// Rule KEY-SYM: the shape of a key that is a Symbol and nothing else
    /// (ECMA-262 7.1.19 ToPropertyKey keeps a Symbol): it may name every
    /// Symbol-keyed property (a well-known symbol's, a registry symbol's:
    /// `key_may_name_str`) and no String name, so no global binding read
    /// (9.1.1.2) and no named String member. Interned once.
    pub fn any_symbol_shape(&mut self) -> KeyShapeId {
        if let Some(id) = self.any_symbol_key {
            return id;
        }
        let id = self.intern_key_shape(KeyShape {
            globs: vec![vec![SYM_ANY.to_string()]],
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        });
        self.any_symbol_key = Some(id);
        id
    }

    /// Rule K7: the shape of a key that is a String containing `c` (the
    /// glob `*c*`), interned as `any_string_shape` is: it may spell a
    /// Number key, and with `c` no IdentifierPart it spells no built-in
    /// member name.
    pub fn infix_shape(&mut self, c: char) -> KeyShapeId {
        if self.key_shapes.is_empty() {
            self.key_shapes.push(KeyShape {
                globs: Vec::new(),
                free: Vec::new(),
                except: Vec::new(),
                numeric: false,
            });
        }
        let s = KeyShape {
            globs: vec![vec![String::new(), c.to_string(), String::new()]],
            free: Vec::new(),
            except: Vec::new(),
            numeric: false,
        };
        if let Some(&id) = self.key_shape_ids.get(&s) {
            return id;
        }
        let id = self.key_shapes.len() as KeyShapeId;
        self.key_shapes.push(s.clone());
        self.key_shape_ids.insert(s, id);
        id
    }

    /// May `key` name the member spelled `name`? The one question every
    /// lookup, builtin member and store asks of a computed key. A shaped key
    /// is a String, or a well-known symbol spelled exactly (`KeyShape::of`):
    /// a glob with a hole is a String and never names a symbol (HIR's
    /// `@@__perry_wk_<name>`). Only the any-String shape may be a Number
    /// key, an element or numeric key. The solver's other internal keys
    /// (`#...`, `\u{1}...`) stay possible.
    /// May `key` name `name` as one of its KNOWN strings: the named key, or
    /// a shape with `name` as an exact string (a glob of one piece). A
    /// wildcard (any key, a hole, a free form) knows no string.
    pub fn key_names_known_str(&self, key: Key, name: &str) -> bool {
        match key {
            Key::Named(a) => self.atoms[a as usize] == name,
            Key::Any(0) => false,
            Key::Any(s) => self.key_shapes[s as usize]
                .globs
                .iter()
                .any(|g| g.len() == 1 && g[0] == name),
        }
    }

    /// May a [[Set]] under `key` run the `%Object.prototype%` `__proto__`
    /// setter (ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor step 7 with
    /// the accessor of B.2.2.1; B.2.2.1.2 runs O.[[SetPrototypeOf]](V))?
    /// With `--allow-computed-proto-writes` the program runs every computed
    /// store as Node does, so a key that MAY be the String `"__proto__"`
    /// (7.1.19 ToPropertyKey: an unknown String, a glob that can spell it)
    /// is one that may relink its receiver. Without the flag only a key
    /// whose KNOWN strings include it is one (DECISIONS 217: the program
    /// checks every other computed key and stops before the write).
    pub fn store_key_names_proto(&self, key: Key) -> bool {
        // The `assignpairs` control isolates rule U8's pair bookkeeping: the
        // copy's own any-key store reaches the same relink by this rule.
        let off = self.proto_may_sabotage || self.assign_pairs_sabotage;
        match self.computed_proto_writes && !off {
            true => self.key_may_name_str(key, "__proto__"),
            false => self.key_names_known_str(key, "__proto__"),
        }
    }

    pub fn key_may_name_str(&self, key: Key, name: &str) -> bool {
        match key {
            Key::Named(a) if self.runtime_symbol_ids.contains_key(&a) => false,
            Key::Named(a) => !self.is_internal_atom(a) && self.atoms[a as usize] == name,
            Key::Any(0) => true,
            Key::Any(s) if self.key_shapes[s as usize].excludes(name) => false,
            Key::Any(s) => match name {
                ELEM | NUM_KEY => self.key_shapes[s as usize].may_be_numeric(),
                n if n.starts_with('#') || n.starts_with('\u{1}') => true,
                n if n.starts_with(crate::builtins::WK_PREFIX)
                    || n.starts_with(SF_PREFIX)
                    || n.starts_with(SY_PREFIX) =>
                {
                    self.key_shapes[s as usize]
                        .globs
                        .iter()
                        .any(|g| g.len() == 1 && (g[0] == n || g[0] == SYM_ANY))
                }
                // The `[util.inspect.custom]` hook is a Symbol-keyed entry
                // or a class method HIR names `INSPECT_CUSTOM_METHOD` (the
                // class vtable slot perry-runtime formatting.rs reads); a
                // String key never installs it. Its key is
                // `Symbol.for("nodejs.util.inspect.custom")` (node's own
                // definition, HIR lowers `inspect.custom` to it), so the one
                // shape naming it is that symbol's (`INSPECT_CUSTOM_SF`).
                crate::model::INSPECT_CUSTOM_METHOD => self.key_shapes[s as usize]
                    .globs
                    .iter()
                    .any(|g| g.len() == 1 && (g[0] == INSPECT_CUSTOM_SF || g[0] == SYM_ANY)),
                n => self.key_shapes[s as usize].admits(n),
            },
        }
    }

    /// DECISIONS 217 (owner 10-27 for `__proto__`, 11-05 for `prototype`):
    /// a computed key of unknown string never reads a prototype link, the
    /// `__proto__` accessor or a constructor's `prototype`. A computed read
    /// skips the member under that name; the named forms (`o.__proto__`,
    /// `C.prototype`, `C["prototype"]`, `Reflect.get(C, "prototype")`) read
    /// it.
    pub fn proto_link(name: &str) -> bool {
        matches!(name, "__proto__" | "prototype")
    }

    /// May a string of shape `a` equal one of shape `b`? (0: any key.)
    pub fn shapes_meet(&self, a: KeyShapeId, b: KeyShapeId) -> bool {
        if a == b || a == 0 || b == 0 {
            return true;
        }
        // Rule KEY-SYM: the any-Symbol shape meets a shape that may be a
        // Symbol (a well-known or registry symbol's exact name), never a
        // String glob.
        let left = &self.key_shapes[a as usize];
        let right = &self.key_shapes[b as usize];
        if left.any_symbol_meets(right) || right.any_symbol_meets(left) {
            return true;
        }
        if self.symbol_only_shape(a) != self.symbol_only_shape(b)
            && (left.has_any_symbol() || right.has_any_symbol())
        {
            return false;
        }
        self.key_shapes[a as usize].meets(&self.key_shapes[b as usize])
    }

    pub fn key_may_name(&self, key: Key, a: Atom) -> bool {
        match key {
            Key::Named(b) => a == b,
            Key::Any(s) if self.runtime_symbol_ids.contains_key(&a) => {
                s == 0
                    || self.key_shapes[s as usize]
                        .globs
                        .iter()
                        .any(|g| g.len() == 1 && g[0] == SYM_ANY)
            }
            Key::Any(_) => {
                !self.is_internal_atom(a) && self.key_may_name_str(key, &self.atoms[a as usize])
            }
        }
    }

    /// Store `site`'s key value is a Number on every path: its key node is
    /// whole (not dropped), holds no object and no ⊤, and no primitive kind
    /// but Number. ECMA-262 7.1.19 ToPropertyKey of a Number is its ToString
    /// (7.1.12.1, 6.1.6.1.20): a canonical numeric string (`numeric_key`).
    pub(crate) fn number_key_store(&self, site: SiteId) -> bool {
        self.stores[site as usize].key_value.is_some_and(|n| {
            let n = &self.nodes[n as usize];
            !n.dropped() && n.pts.is_empty() && n.prim != 0 && n.prim & !prim::NUM == 0
        })
    }

    /// May post-birth computed store `site` (key `key`) on template `tm`
    /// write the property named `a`? A Number-keyed store
    /// (`number_key_store`) writes only a canonical numeric name; on an
    /// ordinary object nothing else (10.1.9.2 OrdinarySet: property P only),
    /// on an Array also `length` (10.4.2.1 ArrayDefineOwnProperty).
    pub(crate) fn any_store_may_name(&self, tm: TmplId, site: SiteId, key: Key, a: Atom) -> bool {
        if !self.key_may_name(key, a) {
            return false;
        }
        if !self.number_key_store(site) {
            return true;
        }
        let name = self.atoms[a as usize].as_str();
        crate::solve::numeric_key(name) || (name == "length" && self.tmpl_may_be_array(tm))
    }
}
