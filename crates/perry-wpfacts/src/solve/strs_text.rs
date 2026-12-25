//! Rule R-HTML-WRAP: the Strings CreateHTML (ECMA-262 B.2.2.2.1),
//! `normalize` (22.1.3.15) and TrimString (22.1.3.32.1) give for the String
//! entries of a primitive receiver.
use super::strs::{str_white_space, PLUS_PREFIXES_K};
use crate::model::*;

impl Model {
    /// The text of an entry that is one constant (`None`: a solver entry,
    /// or a spelling that is not the program's String of that spelling).
    fn const_text(&mut self, a: Atom) -> Option<String> {
        let t = self.atoms[a as usize].clone();
        (!self.atom_is_mark(a) && self.str_const_atom(&t) == Some(a)).then_some(t)
    }

    /// `const_text` of a constant the program spells, or generation made: a
    /// rule that lengthens a text reads these only, a finite set, so a
    /// method called on its own result ends.
    fn program_text(&mut self, a: Atom) -> Option<String> {
        let own = (a as usize) < self.sum.n_prog_atoms || self.text_sabotage == Some("htmlrun");
        own.then(|| self.const_text(a)).flatten()
    }

    fn html_tag(&self, op: TextOp) -> Option<(&'static str, &'static str)> {
        match (op, self.text_sabotage) {
            (TextOp::Sub, Some("htmltag")) => TextOp::Sup.html(),
            _ => op.html(),
        }
    }

    /// The result of `op` on a String nothing is known of: a CreateHTML
    /// text starts with its tag (up to the attribute value), any other
    /// result is any String.
    pub(crate) fn html_open_strs(&mut self, op: TextOp) -> StrSet {
        let Some((tag, attr)) = self.html_tag(op).filter(|_| !self.finite_fallback) else {
            return STRS_ALL;
        };
        let p = self.prefix_atom(&html_open(tag, attr));
        let s = self.str_set(&[p]);
        self.run_born(s)
    }

    /// `Cons::TextOp`: `dst` holds the result of `op` for each String entry
    /// of `recv`. Sets only grow, and each entry's results admit every text
    /// the method returns for a String the entry admits, so an entry that
    /// arrives later adds its own.
    pub(crate) fn text_op(&mut self, dst: NodeId, recv: NodeId, arg: NodeId, op: TextOp) {
        let x = &self.nodes[recv as usize];
        if x.prim & prim::STR == 0 {
            return;
        }
        // Entries (`None`: any String).
        let known = x.strs >= STRS_SET0;
        let entries = known.then(|| self.str_atoms(x.strs).to_vec());
        let set = if self.finite_fallback {
            STRS_ALL
        } else if let Some((tag, attr)) = self.html_tag(op) {
            match self.html_strs(entries, arg, tag, attr) {
                Some(s) => s,
                None => return,
            }
        } else {
            self.same_text_strs(entries, op).unwrap_or(STRS_TOP)
        };
        let set = self.generated_strs(set);
        self.add_s(dst, &[], prim::STR, set);
    }

    /// B.2.2.2.1 CreateHTML(string, tag, attribute, value): `<tag`, then
    /// ` attribute="V"` with every `"` of V = ToString(value) replaced by
    /// `&quot;` when there is an attribute, `>`, the string, `</tag>`. A
    /// program constant gives its one text; any other string (value) leaves
    /// the text known up to it. `None`: no attribute value arrived yet.
    fn html_strs(
        &mut self,
        entries: Option<Vec<Atom>>,
        arg: NodeId,
        tag: &str,
        attr: &str,
    ) -> Option<StrSet> {
        // The known starts: up to and with `>`, or (`open`) up to V.
        let mut heads: Vec<String> = Vec::new();
        let mut open = false;
        if attr.is_empty() {
            heads.push(html_open(tag, attr));
        } else if arg == NO_NODE {
            // ToString(undefined).
            heads.push(format!("{}undefined\">", html_open(tag, attr)));
        } else {
            let x = &self.nodes[arg as usize];
            if x.prim == 0 && x.pts.is_empty() {
                return None;
            }
            if x.prim == prim::STR && x.pts.is_empty() && x.strs >= STRS_SET0 {
                for a in self.str_atoms(x.strs).to_vec() {
                    match self.program_text(a) {
                        Some(v) => {
                            let v = v.replace('"', "&quot;");
                            heads.push(format!("{}{v}\">", html_open(tag, attr)));
                        }
                        None => open = true,
                    }
                }
            } else {
                open = true;
            }
            let n = entries.as_ref().map_or(1, |e| e.len());
            if heads.len().saturating_mul(n) > PLUS_PREFIXES_K {
                heads.clear();
                open = true;
            }
        }
        let mut out: Vec<Atom> = Vec::new();
        if open {
            out.push(self.prefix_atom(&html_open(tag, attr)));
        }
        for h in &heads {
            let mut any = entries.is_none();
            for &a in entries.iter().flatten() {
                let t = self
                    .program_text(a)
                    .and_then(|c| self.str_const_atom(&format!("{h}{c}</{tag}>")));
                match t {
                    Some(t) => out.push(t),
                    None => any = true,
                }
            }
            if any {
                out.push(self.prefix_atom(h));
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// The results of `normalize` and the trims (`None`: any String). No
    /// result is longer than its text, and constants give constants.
    fn same_text_strs(&mut self, entries: Option<Vec<Atom>>, op: TextOp) -> Option<StrSet> {
        let mut out: Vec<Atom> = Vec::new();
        for a in entries? {
            out.push(match op {
                TextOp::Normalize => self.normalized_entry(a)?,
                _ => self.trimmed_entry(a, op)?,
            });
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// 22.1.3.15 normalize, for each of its four forms. An ASCII code point
    /// has no decomposition and is no combining mark (UAX #15), so an ASCII
    /// text is itself. In `p X` with `p` ASCII only the last character of
    /// `p` may change, by composition with a mark X starts with (`>` and
    /// U+0338 give U+226F): the characters before it stay.
    fn normalized_entry(&mut self, a: Atom) -> Option<Atom> {
        if let Some(sp) = self.atom_span(a) {
            return self.atoms[sp.r as usize].is_ascii().then_some(a);
        }
        if let Some(p) = self.atom_prefix(a) {
            let keep = match self.text_sabotage {
                Some("normkeep") => p.len(),
                _ => p.len().saturating_sub(1),
            };
            let p = p.is_ascii().then(|| p[..keep].to_string())?;
            return (!p.is_empty()).then(|| self.prefix_atom(&p));
        }
        self.const_text(a).filter(|t| t.is_ascii()).map(|_| a)
    }

    /// 22.1.3.32.1 TrimString. A known prefix that starts with a character
    /// no white space keeps its start; the trailing white space of `p` in
    /// `p X` goes when X is white space only.
    fn trimmed_entry(&mut self, a: Atom, op: TextOp) -> Option<Atom> {
        if self.atom_span(a).is_some() {
            return None;
        }
        if let Some(p) = self.atom_prefix(a) {
            if p.is_empty() || p.starts_with(str_white_space) {
                return None;
            }
            let p = match op {
                TextOp::TrimStart => p,
                _ => p.trim_end_matches(str_white_space),
            }
            .to_string();
            return Some(self.prefix_atom(&p));
        }
        let t = self.const_text(a)?;
        let t = match op {
            TextOp::TrimStart => t.trim_start_matches(str_white_space),
            TextOp::TrimEnd => t.trim_end_matches(str_white_space),
            _ => t.trim_matches(str_white_space),
        };
        self.str_const_atom(t)
    }
}

/// The start of a CreateHTML text: `<tag>`, or `<tag attribute="`.
fn html_open(tag: &str, attr: &str) -> String {
    match attr {
        "" => format!("<{tag}>"),
        _ => format!("<{tag} {attr}=\""),
    }
}
