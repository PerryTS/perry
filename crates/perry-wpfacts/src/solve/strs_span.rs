//! Rule R-SUBSTR-SPAN: the span entry of KEY2b (`str_substring`, ECMA-262
//! 22.1.3.25 `String.prototype.substring`). For a receiver constant `s`
//! and clamped operand intervals `A = [a0, a1]`, `B = [b0, b1]` (each
//! within `[0, len]`) the entry stands for exactly the set
//! `{ s[min(x, y)..max(x, y)] : x in A, y in B }` (substring step 8-10:
//! the smaller index first), the set the rule listed one string per pair
//! before. It is one solver spelling (`SPAN_MARK`, a `\u{1}` entry like
//! the prefix and infix entries): joins, deltas and the content-hash
//! index keep it as one atom. The readers answer from it exactly: a
//! membership or containment test reads the occurrences in `s`, and a
//! reader whose answer is one result per string lists the members
//! (`span_texts`, `flat_strs`), the same rule as before.
//!
//! A span is made only when an operand is not one value, so it holds two
//! indices of one operand `x, x + 1`, whose two lengths `|x - y|`,
//! `|x + 1 - y|` differ: at least two distinct members, never one.
use crate::model::*;

/// The spelling of a span entry: `SPAN_MARK` + `r a0 a1 b0 b1` joined by
/// `\u{1}` (`r` the receiver atom).
pub(crate) const SPAN_MARK: &str = "\u{1}span\u{1}";

/// A span entry: receiver atom `r`, operand intervals `a`, `b`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub r: Atom,
    pub a: (u32, u32),
    pub b: (u32, u32),
}

impl Span {
    fn in_a(&self, p: usize) -> bool {
        (self.a.0 as usize..=self.a.1 as usize).contains(&p)
    }
    fn in_b(&self, p: usize) -> bool {
        (self.b.0 as usize..=self.b.1 as usize).contains(&p)
    }
    /// Is `s[f..t]` (f <= t) a member?
    pub(crate) fn admits_window(&self, f: usize, t: usize) -> bool {
        (self.in_a(f) && self.in_b(t)) || (self.in_b(f) && self.in_a(t))
    }
    /// Does some member hold the positions `[p, p + l)` (l >= 1)? A pair
    /// `x <= p`, `y >= p + l` exists exactly when `a0 <= p, b1 >= p + l`
    /// (take `a0`, `b1`) or the same with the operands swapped.
    pub(crate) fn covers(&self, p: usize, l: usize) -> bool {
        let (a0, a1, b0, b1) = (
            self.a.0 as usize,
            self.a.1 as usize,
            self.b.0 as usize,
            self.b.1 as usize,
        );
        (a0 <= p && b1 >= p + l) || (b0 <= p && a1 >= p + l)
    }
    /// Is "" a member (`x == y` for some pair)?
    pub(crate) fn may_empty(&self) -> bool {
        self.a.0.max(self.b.0) <= self.a.1.min(self.b.1)
    }
    /// Every pair as a window `(f, t)`, f <= t (with repeats).
    pub(crate) fn windows(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let (b0, b1) = (self.b.0 as usize, self.b.1 as usize);
        (self.a.0 as usize..=self.a.1 as usize)
            .flat_map(move |x| (b0..=b1).map(move |y| (x.min(y), x.max(y))))
    }
    /// The number of pairs.
    pub(crate) fn pairs(&self) -> u64 {
        (self.a.1 - self.a.0 + 1) as u64 * (self.b.1 - self.b.0 + 1) as u64
    }
}

/// Positions `p` of `s` where a member starting at `p` with at least `l`
/// characters is no program constant (`str_const_atom`,
/// `representable_string_literal`: a leading `#`, `\u{1}` or
/// `@@__perry_`).
fn bad_starts(s: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    s.char_indices().filter_map(move |(p, c)| match c {
        '#' | '\u{1}' => Some((p, 1)),
        '@' if s[p..].starts_with("@@__perry_") => Some((p, 10)),
        _ => None,
    })
}

/// The occurrences of `w` (non-empty) in `s`, overlapping ones included.
fn occurrences<'a>(s: &'a str, w: &'a str) -> impl Iterator<Item = usize> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        let p = from + s.get(from..)?.find(w)?;
        from = p + 1;
        Some(p)
    })
}

impl Model {
    /// The span entry of atom `a`, if it is one.
    pub(crate) fn atom_span(&self, a: Atom) -> Option<Span> {
        let rest = self.atoms[a as usize].strip_prefix(SPAN_MARK)?;
        let mut it = rest.split('\u{1}').map(|x| x.parse::<u32>().ok());
        let (r, a0, a1, b0, b1) = (
            it.next()??,
            it.next()??,
            it.next()??,
            it.next()??,
            it.next()??,
        );
        Some(Span {
            r,
            a: (a0, a1),
            b: (b0, b1),
        })
    }

    /// The text of the window `(f, t)` of span `sp`.
    pub(crate) fn span_text(&self, sp: &Span, f: usize, t: usize) -> &str {
        &self.atoms[sp.r as usize][f..t]
    }

    /// KEY2b: the entries for receiver atom `r` (ASCII) and the clamped
    /// operand intervals `x`, `y`: the one substring when both are one
    /// index, else the span; `None` when a member is no program constant
    /// (the rule gives any String then, as it did for that member).
    pub(crate) fn substring_entry(
        &mut self,
        r: Atom,
        x: (u32, u32),
        y: (u32, u32),
    ) -> Option<Atom> {
        if x.0 == x.1 && y.0 == y.1 {
            let (f, t) = (x.0.min(y.0) as usize, x.0.max(y.0) as usize);
            let sub = self.atoms[r as usize][f..t].to_string();
            return self.str_const_atom(&sub);
        }
        let (a, b) = if x <= y { (x, y) } else { (y, x) };
        let sp = Span { r, a, b };
        if self.span_has_bad(&sp) {
            return None;
        }
        let key = format!(
            "{SPAN_MARK}{r}\u{1}{}\u{1}{}\u{1}{}\u{1}{}",
            a.0, a.1, b.0, b.1
        );
        Some(self.atom(&key))
    }

    /// Is some member of `sp` no program constant?
    fn span_has_bad(&self, sp: &Span) -> bool {
        let s = &self.atoms[sp.r as usize];
        bad_starts(s).any(|(p, l)| {
            (sp.in_a(p) && sp.b.1 as usize >= p + l) || (sp.in_b(p) && sp.a.1 as usize >= p + l)
        })
    }

    /// Is `name` a member of `sp`?
    pub(crate) fn span_admits(&self, sp: &Span, name: &str) -> bool {
        if name.is_empty() {
            return sp.may_empty();
        }
        let s = &self.atoms[sp.r as usize];
        occurrences(s, name).any(|p| sp.admits_window(p, p + name.len()))
    }

    /// Does some member of `sp` contain `w`?
    pub(crate) fn span_holds(&self, sp: &Span, w: &str) -> bool {
        if w.is_empty() {
            return true;
        }
        let s = &self.atoms[sp.r as usize];
        occurrences(s, w).any(|p| sp.covers(p, w.len()))
    }

    /// The distinct member windows of `sp` (one window per member text).
    pub(crate) fn span_distinct(&self, sp: &Span) -> Vec<(usize, usize)> {
        let mut seen = crate::pts::FxHashMap::default();
        for (f, t) in sp.windows() {
            seen.entry(self.span_text(sp, f, t)).or_insert((f, t));
        }
        let mut v: Vec<_> = seen.into_values().collect();
        v.sort_unstable();
        v
    }

    /// For each end `t` of a member, the shortest member window `(f, t)`
    /// ending there: the start is the largest admissible index below `t`
    /// (`x in A, y = t in B` or the swap).
    pub(crate) fn span_shortest_by_end(&self, sp: &Span) -> Vec<(usize, usize)> {
        let (a0, a1, b0, b1) = (
            sp.a.0 as usize,
            sp.a.1 as usize,
            sp.b.0 as usize,
            sp.b.1 as usize,
        );
        let mut out = Vec::new();
        let mut ends: Vec<usize> = (a0..=a1).chain(b0..=b1).collect();
        ends.sort_unstable();
        ends.dedup();
        for t in ends {
            let mut f = None;
            if sp.in_b(t) && t > a0 {
                f = Some(a1.min(t - 1));
            }
            if sp.in_a(t) && t > b0 {
                let g = b1.min(t - 1);
                f = Some(f.map_or(g, |f: usize| f.max(g)));
            }
            if let Some(f) = f {
                out.push((f, t));
            }
        }
        out
    }

    /// Does set `s` hold a span entry?
    pub(crate) fn strs_has_span(&self, s: StrSet) -> bool {
        self.str_atoms(s)
            .iter()
            .any(|&a| self.atom_span(a).is_some())
    }

    /// Set `s` with each span replaced by its members (interned): the set
    /// KEY2b listed before R-SUBSTR-SPAN, for the readers whose answer is
    /// one result per string. `s` itself when it holds no span.
    pub(crate) fn flat_strs(&mut self, s: StrSet) -> StrSet {
        if !self.strs_has_span(s) {
            return s;
        }
        let mut out = Vec::new();
        for a in self.str_atoms(s).to_vec() {
            let Some(sp) = self.atom_span(a) else {
                out.push(a);
                continue;
            };
            for (f, t) in self.span_distinct(&sp) {
                let text = self.span_text(&sp, f, t).to_string();
                // A span holds program constants only (`substring_entry`).
                out.push(self.str_const_atom(&text).expect("span member"));
            }
        }
        out.sort_unstable();
        out.dedup();
        let flat = self.str_set(&out);
        if s & STRS_RUN != 0 {
            self.run_born(flat)
        } else {
            flat
        }
    }

    /// The atoms of set `s` with its spans listed (`flat_strs`).
    pub(crate) fn flat_atoms(&mut self, s: StrSet) -> Vec<Atom> {
        let f = self.flat_strs(s);
        self.str_atoms(f).to_vec()
    }

    /// Rule K7 on a span: the character no IdentifierPart each member
    /// surely holds (its first one), `None` when a member holds none. A
    /// member `s[f..t]` holds `s[next(f)]` when `next(f) < t`; the
    /// shortest partner `t` of each start `f` decides.
    pub(crate) fn span_sure_chars(&self, sp: &Span) -> Option<Vec<char>> {
        if sp.may_empty() {
            return None;
        }
        let s = self.atoms[sp.r as usize].as_bytes();
        let sure = |c: u8| c.is_ascii() && !c.is_ascii_alphanumeric() && c != b'_' && c != b'$';
        let mut next = vec![usize::MAX; s.len() + 1];
        for i in (0..s.len()).rev() {
            next[i] = if sure(s[i]) { i } else { next[i + 1] };
        }
        let mut out = Vec::new();
        let starts = (sp.a.0..=sp.a.1).chain(sp.b.0..=sp.b.1);
        for f in starts {
            let f = f as usize;
            let mut partner = None;
            if sp.in_a(f) && sp.b.1 as usize >= f {
                partner = Some((sp.b.0 as usize).max(f));
            }
            if sp.in_b(f) && sp.a.1 as usize >= f {
                let t = (sp.a.0 as usize).max(f);
                partner = Some(partner.map_or(t, |p: usize| p.min(t)));
            }
            let Some(t) = partner else { continue };
            if next[f] >= t {
                return None;
            }
            out.push(s[next[f]] as char);
        }
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// A span as dump text.
    pub(crate) fn span_dec(&self, sp: &Span) -> String {
        let s = &self.atoms[sp.r as usize];
        let head: String = s.chars().take(24).collect();
        format!(
            "span({head:?}{}, len {}, [{},{}], [{},{}])",
            if head.len() < s.len() { ".." } else { "" },
            s.len(),
            sp.a.0,
            sp.a.1,
            sp.b.0,
            sp.b.1
        )
    }
}
