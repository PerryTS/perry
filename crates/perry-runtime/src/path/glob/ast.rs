//! One path segment's glob as a regular expression: minimatch's `ast.js` and
//! `brace-expressions.js`, over UTF-16 units as they are in JavaScript.

use super::{MAX_NESTING, MAX_SOURCE};

/// minimatch's `maxExtglobRecursion` default.
const MAX_EXTGLOB_DEPTH: usize = 2;
/// Nodes one segment may take; a negative extglob copies what follows it.
const MAX_NODES: usize = 1 << 20;

fn is(u: u16, c: char) -> bool {
    u32::from(u) == c as u32
}

fn one_of(u: u16, set: &str) -> bool {
    char::from_u32(u32::from(u)).is_some_and(|c| set.contains(c))
}

/// A segment's regular expression.
pub(super) struct Source {
    pub(super) src: String,
    /// The segment's text when it holds no wildcard.
    pub(super) literal: Option<String>,
    /// The expression needs Unicode mode (a POSIX class).
    pub(super) unicode: bool,
}

#[derive(Clone)]
enum Part {
    Text(Vec<u16>),
    Node(usize),
}

struct Node {
    /// The extglob's type, `None` for a run of text and extglobs.
    kind: Option<char>,
    parent: Option<usize>,
    /// The position in the parent at construction. Adoption moves nodes and leaves it.
    parent_index: usize,
    /// Index into `Ast::lists`: a usurping node shares its grandchild's list.
    list: usize,
    /// An extglob whose body is empty (`!()`). A copy does not carry it.
    empty: bool,
    magic: bool,
    unicode: bool,
}

#[derive(Default)]
struct Ast {
    nodes: Vec<Node>,
    lists: Vec<Vec<Part>>,
    /// The `!` extglobs the parser met.
    negatives: Vec<usize>,
    filled: bool,
    too_large: bool,
}

const ROOT: usize = 0;

/// A `(` group being parsed.
struct Open {
    node: usize,
    arm: usize,
    arms: Vec<usize>,
    /// Where the group's type character is, and its depth.
    at: usize,
    depth: usize,
}

/// minimatch's adoptionMap: an `outer` extglob takes an `inner` one's arms as its own.
fn adopts(outer: char, inner: char) -> bool {
    match outer {
        '!' | '@' => inner == '@',
        '?' => inner == '?' || inner == '@',
        '*' => "*+?@".contains(inner),
        '+' => inner == '+' || inner == '@',
        _ => false,
    }
}

/// minimatch's adoptionWithSpaceMap: as `adopts`, adding an empty arm.
fn adopts_with_space(outer: char, inner: char) -> bool {
    match outer {
        '!' | '@' => inner == '?',
        '+' => inner == '?' || inner == '*',
        _ => false,
    }
}

/// minimatch's adoptionAnyMap.
fn adopts_any(outer: char, inner: char) -> bool {
    adopts(outer, inner) || adopts_with_space(outer, inner)
}

/// minimatch's usurpMap: the type `outer` becomes when its only child is an `inner`.
fn usurps(outer: char, inner: char) -> Option<char> {
    match (outer, inner) {
        ('!', '!') => Some('@'),
        ('?', '*' | '+') | ('+', '?' | '*') => Some('*'),
        ('@', _) => Some(inner),
        _ => None,
    }
}

impl Ast {
    fn add(&mut self, kind: Option<char>, parent: Option<usize>) -> usize {
        self.too_large |= self.nodes.len() >= MAX_NODES;
        let parent_index = parent.map_or(0, |p| self.parts(p).len());
        self.lists.push(Vec::new());
        self.nodes.push(Node {
            kind,
            parent,
            parent_index,
            list: self.lists.len() - 1,
            empty: false,
            magic: kind.is_some(),
            unicode: false,
        });
        let node = self.nodes.len() - 1;
        if kind == Some('!') && !self.filled {
            self.negatives.push(node);
        }
        node
    }

    fn parts(&self, node: usize) -> &[Part] {
        &self.lists[self.nodes[node].list]
    }

    fn push(&mut self, node: usize, part: Part) {
        if matches!(&part, Part::Text(t) if t.is_empty()) {
            return;
        }
        let list = self.nodes[node].list;
        self.lists[list].push(part);
    }

    /// The extglob whose type character is at `i`, met in a group of type `outer` at
    /// `depth`: its type and the depth inside it.
    fn extglob_at(s: &[u16], i: usize, outer: Option<char>, depth: usize) -> Option<(char, usize)> {
        let c = char::from_u32(u32::from(s[i])).filter(|c| "!?+*@".contains(*c))?;
        if !s.get(i + 1).is_some_and(|&u| is(u, '(')) {
            return None;
        }
        match outer {
            Some(outer) if adopts_any(outer, c) => Some((c, depth)),
            _ if depth <= MAX_EXTGLOB_DEPTH => Some((c, depth + 1)),
            _ => None,
        }
    }

    /// minimatch's `parseAST`, with a stack in place of its recursion. A `(` left open
    /// makes the rest of the segment, from the outermost such group, plain glob text.
    fn parse(s: &[u16]) -> Ast {
        let mut ast = Ast::default();
        ast.add(None, None);
        let mut stack: Vec<Open> = Vec::new();
        let mut acc: Vec<u16> = Vec::new();
        // A group neither starts nor ends inside a class, so one state serves them all.
        let (mut in_class, mut class_start, mut class_neg) = (false, 0, false);
        let mut i = 0;
        while i < s.len() {
            let c = s[i];
            i += 1;
            if in_class {
                if i == class_start + 1 {
                    class_neg = one_of(c, "^!");
                } else if is(c, ']') && !(i == class_start + 2 && class_neg) {
                    in_class = false;
                }
                acc.push(c);
                continue;
            }
            if is(c, '[') {
                (in_class, class_start, class_neg) = (true, i, false);
                acc.push(c);
                continue;
            }
            let (outer, depth, parent) = match stack.last() {
                Some(open) => (ast.nodes[open.node].kind, open.depth, open.arm),
                None => (None, 0, ROOT),
            };
            if let Some((kind, depth)) = Self::extglob_at(s, i - 1, outer, depth) {
                ast.push(parent, Part::Text(std::mem::take(&mut acc)));
                let node = ast.add(Some(kind), Some(parent));
                ast.push(parent, Part::Node(node));
                let arm = ast.add(None, Some(node));
                stack.push(Open {
                    node,
                    arm,
                    arms: Vec::new(),
                    at: i - 1,
                    depth,
                });
                i += 1;
                continue;
            }
            let Some(open) = stack.last_mut().filter(|_| one_of(c, "|)")) else {
                acc.push(c);
                continue;
            };
            let text = std::mem::take(&mut acc);
            let (node, arm) = (open.node, open.arm);
            open.arms.push(arm);
            if is(c, '|') {
                open.arm = ast.add(None, Some(node));
                ast.push(arm, Part::Text(text));
                continue;
            }
            // minimatch marks the group empty whenever no text ends its last arm.
            ast.nodes[node].empty = text.is_empty();
            ast.push(arm, Part::Text(text));
            ast.too_large |= stack.len() > MAX_NESTING;
            let list = ast.nodes[node].list;
            let arms = stack.pop().map_or(Vec::new(), |open| open.arms);
            ast.lists[list].extend(arms.into_iter().map(Part::Node));
        }
        match stack.first() {
            None => ast.push(ROOT, Part::Text(acc)),
            Some(open) => {
                let (node, at) = (open.node, open.at);
                ast.negatives.retain(|&n| n < node);
                ast.set_text(node, s[at..].to_vec());
            }
        }
        ast
    }

    /// Turns an extglob into plain text.
    fn set_text(&mut self, node: usize, text: Vec<u16>) {
        self.lists.push(vec![Part::Text(text)]);
        self.nodes[node].list = self.lists.len() - 1;
        self.nodes[node].kind = None;
        self.nodes[node].magic = false;
    }

    /// The extglob that is a `child`'s only part, and its type.
    fn only_extglob(&self, child: usize) -> Option<(usize, char)> {
        match self.parts(child) {
            [Part::Node(gc)] if self.nodes[child].kind.is_none() => {
                Some((*gc, self.nodes[*gc].kind?))
            }
            _ => None,
        }
    }

    /// minimatch's `#flatten`: `+(@(a|b))` becomes `+(a|b)`, `@(!(a))` becomes `!(a)`.
    fn flatten(&mut self, node: usize) {
        if self.nodes[node].kind.is_none() {
            for i in 0..self.parts(node).len() {
                if let Part::Node(child) = self.parts(node)[i] {
                    self.flatten(child);
                }
            }
            return;
        }
        for _ in 0..10 {
            let mut done = true;
            let mut i = 0;
            while i < self.parts(node).len() {
                let Some(kind) = self.nodes[node].kind else {
                    return;
                };
                if let Part::Node(child) = self.parts(node)[i] {
                    self.flatten(child);
                    if let Some((gc, inner)) = self.only_extglob(child) {
                        if adopts(kind, inner) {
                            done = false;
                            self.adopt(node, i, gc);
                        } else if adopts_with_space(kind, inner) {
                            done = false;
                            let blank = self.add(None, Some(gc));
                            let list = self.nodes[gc].list;
                            self.lists[list].push(Part::Node(blank));
                            let blank = self.nodes[blank].list;
                            self.lists[blank].push(Part::Text(Vec::new()));
                            self.adopt(node, i, gc);
                        } else if self.parts(node).len() == 1
                            && let Some(kind) = usurps(kind, inner)
                        {
                            done = false;
                            self.nodes[node].list = self.nodes[gc].list;
                            let parts = self.parts(node).to_vec();
                            self.set_parent(&parts, node);
                            self.nodes[node].kind = Some(kind);
                            self.nodes[node].empty = false;
                        }
                    }
                }
                i += 1;
            }
            if done {
                return;
            }
        }
    }

    fn adopt(&mut self, node: usize, i: usize, gc: usize) {
        let parts = self.parts(gc).to_vec();
        self.set_parent(&parts, node);
        let list = self.nodes[node].list;
        self.lists[list].splice(i..=i, parts);
    }

    fn set_parent(&mut self, parts: &[Part], parent: usize) {
        for part in parts {
            if let Part::Node(p) = part {
                self.nodes[*p].parent = Some(parent);
            }
        }
    }

    /// minimatch's `#fillNegs`: a negative extglob also excludes what follows it.
    fn fill_negatives(&mut self) {
        self.filled = true;
        while let Some(negative) = self.negatives.pop() {
            if self.nodes[negative].kind != Some('!') {
                continue;
            }
            let mut p = negative;
            while let Some(pp) = self.nodes[p].parent {
                if self.nodes[pp].kind.is_none() {
                    let mut i = self.nodes[p].parent_index + 1;
                    while i < self.parts(pp).len() {
                        for arm in self.parts(negative).to_vec() {
                            if let Part::Node(arm) = arm {
                                let part = self.parts(pp)[i].clone();
                                self.copy_in(arm, part);
                            }
                        }
                        i += 1;
                    }
                }
                p = pp;
            }
            if self.too_large {
                return;
            }
        }
    }

    fn copy_in(&mut self, node: usize, part: Part) {
        let part = match part {
            Part::Node(from) if !self.too_large => {
                let copy = self.add(self.nodes[from].kind, Some(node));
                for part in self.parts(from).to_vec() {
                    self.copy_in(copy, part);
                }
                Part::Node(copy)
            }
            part => part,
        };
        self.push(node, part);
    }

    fn is_start(&self, mut node: usize) -> bool {
        while let Some(parent) = self.nodes[node].parent {
            for i in 0..self.nodes[node].parent_index {
                match self.parts(parent).get(i) {
                    Some(Part::Node(p)) if self.nodes[*p].kind == Some('!') => {}
                    _ => return false,
                }
            }
            node = parent;
        }
        true
    }

    fn is_end(&self, mut node: usize) -> bool {
        while let Some(parent) = self.nodes[node].parent {
            if self.nodes[parent].kind == Some('!') {
                return true;
            }
            if self.nodes[node].kind.is_some()
                && self.nodes[node].parent_index + 1 != self.parts(parent).len()
            {
                return false;
            }
            node = parent;
        }
        true
    }

    fn text(&self, node: usize, out: &mut Vec<u16>) {
        let kind = self.nodes[node].kind;
        if let Some(kind) = kind {
            out.push(kind as u16);
            out.push('(' as u16);
        }
        for (i, part) in self.parts(node).iter().enumerate() {
            if i > 0 && kind.is_some() {
                out.push('|' as u16);
            }
            match part {
                Part::Text(text) => out.extend(text),
                Part::Node(p) => self.text(*p, out),
            }
        }
        if kind.is_some() {
            out.push(')' as u16);
        }
    }

    /// minimatch's `toRegExpSource`. `None` when the source would exceed `MAX_SOURCE`.
    fn source(&mut self, node: usize, allow_dot: Option<bool>) -> Option<NodeSource> {
        match self.nodes[node].kind {
            None => self.run_source(node, allow_dot),
            Some(kind) => self.extglob_source(node, kind, allow_dot == Some(true)),
        }
    }

    fn run_source(&mut self, node: usize, allow_dot: Option<bool>) -> Option<NodeSource> {
        let dot = allow_dot == Some(true);
        let (is_start, is_end) = (self.is_start(node), self.is_end(node));
        let parts = self.parts(node).to_vec();
        let text_only = !parts.iter().any(|p| matches!(p, Part::Node(_)));
        let mut src = Vec::new();
        for part in &parts {
            let (magic, unicode) = match part {
                Part::Text(text) => glob_source(text, is_start && is_end && text_only, &mut src),
                Part::Node(p) => {
                    let part = self.source(*p, allow_dot)?;
                    src.extend(part.src);
                    (part.magic, part.unicode)
                }
            };
            self.nodes[node].magic |= magic;
            self.nodes[node].unicode |= unicode;
            if src.len() > MAX_SOURCE {
                return None;
            }
        }
        let mut guard = "";
        if is_start
            && let Some(Part::Text(first)) = parts.first()
            && !(parts.len() == 1
                && first.iter().all(|&u| is(u, '.'))
                && matches!(first.len(), 1 | 2))
        {
            let wild = |i: usize| src.get(i).is_some_and(|&u| one_of(u, "[."));
            let dots = |n: usize| {
                src.iter()
                    .take(2 * n)
                    .copied()
                    .eq("\\.".repeat(n).encode_utf16())
            };
            if (dot && wild(0)) || (dots(1) && wild(2)) || (dots(2) && wild(4)) {
                guard = "(?!(?:^|/)\\.\\.?(?:$|/))";
            } else if !dot && wild(0) {
                guard = NO_DOT;
            }
        }
        let in_negative = self.nodes[node]
            .parent
            .is_some_and(|p| self.nodes[p].kind == Some('!'));
        let mut out: Vec<u16> = guard.encode_utf16().collect();
        let start = out.len();
        out.extend(src);
        if is_end && in_negative {
            out.extend("(?:$|\\/)".encode_utf16());
        }
        Some(NodeSource {
            src: out,
            start,
            magic: self.nodes[node].magic,
            unicode: self.nodes[node].unicode,
        })
    }

    fn extglob_source(&mut self, node: usize, kind: char, dot: bool) -> Option<NodeSource> {
        let (is_start, is_end) = (self.is_start(node), self.is_end(node));
        let body = self.arms_source(node, is_start && is_end, dot)?;
        // A whole-segment extglob with an empty body is the literal text (`@()`).
        if is_start && is_end && body.is_empty() && kind != '!' {
            let mut text = Vec::new();
            self.text(node, &mut text);
            self.set_text(node, text.clone());
            return Some(NodeSource {
                src: text,
                start: 0,
                magic: false,
                unicode: false,
            });
        }
        let repeated = kind == '*' || kind == '+';
        let mut body_dot = Vec::new();
        if repeated && !dot {
            body_dot = self.arms_source(node, is_start && is_end, true)?;
            if body_dot == body {
                body_dot.clear();
            }
        }
        let no_dot = if is_start && !dot { NO_DOT } else { "" };
        let mut src: Vec<u16> = Vec::new();
        let mut put = |parts: &[&[u16]]| parts.iter().for_each(|p| src.extend(*p));
        let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
        if kind == '!' && self.nodes[node].empty {
            put(&[&u(no_dot), &u("[^/]+?")]);
        } else if kind == '!' {
            put(&[&u("(?:(?!(?:"), &body, &u("))"), &u(no_dot), &u("[^/]*?)")]);
        } else if body_dot.is_empty() {
            let close = if kind == '@' {
                ")".into()
            } else {
                format!("){kind}")
            };
            put(&[&u("(?:"), &body, &u(&close)]);
        } else {
            let close = if kind == '*' { ")*?)?" } else { ")*?)" };
            put(&[&u("(?:(?:"), &body, &u(")(?:"), &body_dot, &u(close)]);
        }
        (src.len() <= MAX_SOURCE).then_some(NodeSource {
            src,
            start: 0,
            magic: true,
            unicode: self.nodes[node].unicode,
        })
    }

    /// minimatch's `#partsToRegExp`.
    fn arms_source(&mut self, node: usize, whole: bool, dot: bool) -> Option<Vec<u16>> {
        let mut out = Vec::new();
        let mut first = true;
        for part in self.parts(node).to_vec() {
            let Part::Node(arm) = part else { continue };
            let arm = self.source(arm, Some(dot))?;
            self.nodes[node].unicode |= arm.unicode;
            if whole && arm.src.is_empty() {
                continue;
            }
            if !first {
                out.push('|' as u16);
            }
            first = false;
            out.extend(arm.src);
            if out.len() > MAX_SOURCE {
                return None;
            }
        }
        Some(out)
    }
}

const NO_DOT: &str = "(?!\\.)";

struct NodeSource {
    /// The guard at a segment's start, then the source.
    src: Vec<u16>,
    /// Where the source starts in `src`.
    start: usize,
    magic: bool,
    unicode: bool,
}

/// A segment's source, `None` when it would exceed `MAX_SOURCE` or the parser's limits.
pub(super) fn segment_source(segment: &str) -> Option<Source> {
    let segment: Vec<u16> = segment.encode_utf16().collect();
    let mut ast = Ast::parse(&segment);
    if ast.too_large {
        return None;
    }
    ast.flatten(ROOT);
    ast.fill_negatives();
    if ast.too_large {
        return None;
    }
    let root = ast.source(ROOT, None)?;
    // minimatch's `unescape`: the text a source without wildcards stands for.
    let literal = (!root.magic).then(|| {
        let mut out = Vec::new();
        let mut units = root.src[root.start..].iter();
        while let Some(&u) = units.next() {
            match is(u, '\\') {
                true => out.extend(units.next()),
                false => out.push(u),
            }
        }
        // Without a class every astral character of the segment is whole.
        String::from_utf16_lossy(&out)
    });
    // Half of an astral class member is written as an escape.
    let mut src = String::new();
    for c in char::decode_utf16(root.src) {
        match c {
            Ok(c) => src.push(c),
            Err(half) => src.push_str(&format!("\\u{:04X}", half.unpaired_surrogate())),
        }
    }
    Some(Source {
        src,
        literal,
        unicode: root.unicode,
    })
}

/// A regular-expression literal for `u`, valid with or without Unicode mode.
fn push_escaped(out: &mut Vec<u16>, u: u16) {
    if one_of(u, "^$\\.*+?()[]{}|/") {
        out.push('\\' as u16);
    }
    out.push(u);
}

/// minimatch's `#parseGlob` on text that holds no extglob: (magic, needs Unicode mode).
fn glob_source(glob: &[u16], no_empty: bool, out: &mut Vec<u16>) -> (bool, bool) {
    let star = if no_empty && glob.iter().all(|&u| is(u, '*')) {
        "[^/]+?"
    } else {
        "[^/]*?"
    };
    let (mut magic, mut unicode, mut in_star) = (false, false, false);
    // A `[` with no `]` after it is a literal, found without scanning the rest.
    let last_close = glob.iter().rposition(|&u| is(u, ']'));
    let mut i = 0;
    while i < glob.len() {
        let c = glob[i];
        if is(c, '*') {
            if !in_star {
                out.extend(star.encode_utf16());
            }
            (in_star, magic) = (true, true);
            i += 1;
            continue;
        }
        in_star = false;
        if is(c, '[')
            && last_close.is_some_and(|close| close > i)
            && let Some(class) = glob_class(glob, i)
        {
            out.extend(class.src);
            magic |= class.magic;
            unicode |= class.unicode;
            i += class.consumed;
            continue;
        }
        if is(c, '?') {
            out.extend("[^/]".encode_utf16());
            magic = true;
        } else {
            push_escaped(out, c);
        }
        i += 1;
    }
    (magic, unicode)
}

/// minimatch's POSIX classes: (name, class body, negated, needs Unicode mode).
const POSIX_CLASSES: &[(&str, &str, bool, bool)] = &[
    ("[:alnum:]", "\\p{L}\\p{Nl}\\p{Nd}", false, true),
    ("[:alpha:]", "\\p{L}\\p{Nl}", false, true),
    ("[:ascii:]", "\\x00-\\x7f", false, false),
    ("[:blank:]", "\\p{Zs}\\t", false, true),
    ("[:cntrl:]", "\\p{Cc}", false, true),
    ("[:digit:]", "\\p{Nd}", false, true),
    ("[:graph:]", "\\p{Z}\\p{C}", true, true),
    ("[:lower:]", "\\p{Ll}", false, true),
    ("[:print:]", "\\p{C}", false, true),
    ("[:punct:]", "\\p{P}", false, true),
    ("[:space:]", "\\p{Z}\\t\\r\\n\\v\\f", false, true),
    ("[:upper:]", "\\p{Lu}", false, true),
    ("[:word:]", "\\p{L}\\p{Nl}\\p{Nd}\\p{Pc}", false, true),
    ("[:xdigit:]", "A-Fa-f0-9", false, false),
];

struct Class {
    src: Vec<u16>,
    magic: bool,
    consumed: usize,
    unicode: bool,
}

/// minimatch's `parseClass` at the `[` at `pos`; `None` when the class is not closed.
fn glob_class(glob: &[u16], pos: usize) -> Option<Class> {
    let esc = |u: u16| -> Vec<u16> {
        let escaped = one_of(u, "[]\\-").then_some('\\' as u16);
        escaped.into_iter().chain([u]).collect()
    };
    let nothing = || Class {
        src: "$.".encode_utf16().collect(),
        magic: true,
        consumed: glob.len() - pos,
        unicode: false,
    };
    let (mut ranges, mut negs): (Vec<Vec<u16>>, Vec<&str>) = (Vec::new(), Vec::new());
    let (mut i, mut saw_start, mut negate, mut end_pos) = (pos + 1, false, false, pos);
    let mut range_start: Option<u16> = None;
    let mut unicode = false;
    'scan: while i < glob.len() {
        let c = glob[i];
        if one_of(c, "!^") && i == pos + 1 {
            negate = true;
            i += 1;
            continue;
        }
        if is(c, ']') && saw_start {
            end_pos = i + 1;
            break;
        }
        saw_start = true;
        if is(c, '[') {
            for &(name, source, negated, needs_unicode) in POSIX_CLASSES {
                if glob[i..]
                    .iter()
                    .copied()
                    .take(name.len())
                    .eq(name.encode_utf16())
                {
                    if range_start.is_some() {
                        return Some(nothing());
                    }
                    i += name.len();
                    unicode |= needs_unicode;
                    if negated {
                        negs.push(source);
                    } else {
                        ranges.push(source.encode_utf16().collect());
                    }
                    continue 'scan;
                }
            }
        }
        let next = |n: usize, c: char| glob.get(i + n).is_some_and(|&u| is(u, c));
        if let Some(start) = range_start.take() {
            if c > start {
                ranges.push([esc(start), vec!['-' as u16], esc(c)].concat());
            } else if c == start {
                ranges.push(esc(c));
            }
            i += 1;
        } else if next(1, '-') && next(2, ']') {
            ranges.push([esc(c), esc('-' as u16)].concat());
            i += 2;
        } else if next(1, '-') {
            range_start = Some(c);
            i += 2;
        } else {
            ranges.push(esc(c));
            i += 1;
        }
    }
    if end_pos < i {
        return None;
    }
    if ranges.is_empty() && negs.is_empty() {
        return Some(nothing());
    }
    let consumed = end_pos - pos;
    // One plain unit is that unit, not a class.
    if negs.is_empty()
        && !negate
        && let [range] = ranges.as_slice()
        && let [unit] | [0x5C, unit] = range[..]
    {
        let mut src = Vec::new();
        push_escaped(&mut src, unit);
        return Some(Class {
            src,
            magic: false,
            consumed,
            unicode: false,
        });
    }
    let class = |negate: bool, body: Vec<u16>| -> Vec<u16> {
        let open = if negate { "[^" } else { "[" };
        open.encode_utf16()
            .chain(body)
            .chain([']' as u16])
            .collect()
    };
    let (sranges, snegs) = (
        class(negate, ranges.concat()),
        class(!negate, negs.concat().encode_utf16().collect()),
    );
    let src = match (ranges.is_empty(), negs.is_empty()) {
        (false, false) => {
            let (open, bar, close) = (['(' as u16], ['|' as u16], [')' as u16]);
            [&open[..], &sranges, &bar, &snegs, &close].concat()
        }
        (false, true) => sranges,
        _ => snegs,
    };
    Some(Class {
        src,
        magic: true,
        consumed,
        unicode,
    })
}
