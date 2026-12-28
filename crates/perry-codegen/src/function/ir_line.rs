//! A function's printed text, split into lines once, each line parsed once.
//!
//! The passes that finish a function's text (`TextFinish::apply`: the root
//! lowering, the leaf marks, the reload reuse, the landing-pad retype, the
//! phi predecessors) all ask the same questions about a line: what it
//! defines, which operation it is, which pointer it reads or writes, which
//! function it calls, which locals it mentions. [`Body::parse`] answers them
//! once, in one walk over the text, and every pass decides on the answer.
//! A pass that replaces a line pushes the new text through the same parser
//! ([`Edit::push`]), so a later pass never sees a line without its form.
//!
//! All text lives in one buffer: the function as printed, then the lines the
//! passes wrote. Lines, names and operands are ranges into it.

use crate::gc_call_effects::{COLD_SITE, SHADOW_SLOT_BIND, SHADOW_SLOT_SET};

/// The call-site attribute that keeps the statepoint rewrite off a call.
pub(crate) const GC_LEAF: &str = " \"gc-leaf-function\"";

/// One local (`%x`) or global (`@x`) name of the function. Equal names have
/// equal ids, so a per-name fact is one vector index away.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Name(u32);

impl Name {
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// A range of the buffer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Span {
    start: u32,
    end: u32,
}

/// The value types the root lowering tells apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ty {
    I64,
    Double,
    /// `ptr addrspace(1)`: a GC reference.
    Root,
    Other,
}

impl Ty {
    /// The type of a word a JSValue slot holds, as LLVM spells it.
    pub(crate) fn word(self) -> Option<&'static str> {
        match self {
            Ty::I64 => Some("i64"),
            Ty::Double => Some("double"),
            Ty::Root | Ty::Other => None,
        }
    }
}

/// A call or invoke site. Offsets count from the start of the line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Site {
    /// The directly called function; `None` for an indirect call and for
    /// inline asm.
    pub(crate) callee: Option<Name>,
    /// Where a call-site attribute goes: past the argument list and the
    /// `cold` of a slow arm. `None` when the argument list does not close.
    pub(crate) args_end: Option<u32>,
    /// The end of the site itself: the end of a call's line, the ` to label`
    /// of an invoke.
    pub(crate) end: u32,
    pub(crate) invoke: bool,
    /// `musttail` or `notail`.
    pub(crate) fixed_tail: bool,
    pub(crate) asm: bool,
    /// Carries `"gc-leaf-function"`.
    pub(crate) leaf: bool,
    /// Nothing but `cold` follows the argument list.
    pub(crate) bare: bool,
    /// No parenthesis between the opcode and the callee's own (a return type
    /// such as `ptr addrspace(1)` has one).
    pub(crate) plain_type: bool,
}

/// What a line does, as far as a text pass asks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    /// `name:` at column 0. `bare`: nothing follows the colon.
    Label {
        name: Name,
        bare: bool,
    },
    /// `alloca i64` / `alloca double`, without anything after the type.
    Alloca(Ty),
    /// `load T, ptr P` with `P` the whole tail.
    Load {
        ty: Ty,
        ptr: Name,
    },
    /// `store T V, ptr P` with `P` the whole tail.
    Store {
        ty: Ty,
        value: Span,
        /// `V` when it is a local.
        local: Option<Name>,
        ptr: Name,
    },
    /// `bitcast i64 %x to double` or `bitcast double %x to i64`.
    WordCast {
        to: Ty,
        src: Name,
    },
    /// `and i64 %x, C` / `add i64 %x, C` with a literal `C`.
    And {
        lhs: Name,
        rhs: i64,
    },
    Add {
        lhs: Name,
        rhs: i64,
    },
    /// The root box (`precise_roots::root_box`) of `bits`.
    RootBox {
        bits: Name,
    },
    /// The root reload launder of `root`.
    Launder {
        root: Name,
    },
    /// The directive `call void @js_shadow_slot_bind(i32 slot, ptr P)`.
    ShadowBind {
        slot: u32,
        ptr: Name,
    },
    /// The directive `call void @js_shadow_slot_set(..)`.
    ShadowSet,
    Call(Site),
    /// `landingpad { ptr, i32 } catch ptr null`.
    CatchAllPad,
    Phi,
    Other,
}

/// One line and its parsed form.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    text: Span,
    /// The local the line defines.
    pub(crate) result: Option<Name>,
    pub(crate) op: Op,
    mentions: Span,
}

/// One `%name` on a line, at `at` bytes from the line's start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mention {
    pub(crate) name: Name,
    pub(crate) at: u32,
}

/// The names of a function: an open-addressing index over spans of the
/// buffer. A local's span leaves out the `%`, so a block label and its uses
/// are one name; a global's keeps the `@`.
struct Names {
    spans: Vec<Span>,
    hashes: Vec<u32>,
    slots: Vec<u32>,
}

const FREE: u32 = u32::MAX;
const HASH_START: u32 = 0x811C_9DC5;

#[inline(always)]
fn hash_byte(hash: u32, byte: u8) -> u32 {
    (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
}

impl Names {
    fn with_capacity(names: usize) -> Self {
        let slots = (names * 2).next_power_of_two().max(64);
        Names {
            spans: Vec::with_capacity(names),
            hashes: Vec::with_capacity(names),
            slots: vec![FREE; slots],
        }
    }

    #[inline(always)]
    fn slot(hash: u32, mask: usize) -> usize {
        (hash ^ (hash >> 15)) as usize & mask
    }

    #[inline]
    fn intern(&mut self, buf: &[u8], span: Span, hash: u32) -> Name {
        let text = &buf[span.start as usize..span.end as usize];
        let mask = self.slots.len() - 1;
        let mut at = Self::slot(hash, mask);
        loop {
            let id = self.slots[at];
            if id == FREE {
                break;
            }
            if self.hashes[id as usize] == hash {
                let other = self.spans[id as usize];
                if &buf[other.start as usize..other.end as usize] == text {
                    return Name(id);
                }
            }
            at = (at + 1) & mask;
        }
        let id = self.spans.len() as u32;
        self.slots[at] = id;
        self.spans.push(span);
        self.hashes.push(hash);
        if self.spans.len() * 2 > self.slots.len() {
            self.grow();
        }
        Name(id)
    }

    fn grow(&mut self) {
        let mask = self.slots.len() * 2 - 1;
        self.slots = vec![FREE; mask + 1];
        for (id, &hash) in self.hashes.iter().enumerate() {
            let mut at = Self::slot(hash, mask);
            while self.slots[at] != FREE {
                at = (at + 1) & mask;
            }
            self.slots[at] = id as u32;
        }
    }
}

/// Bytes of an unquoted local name after its sigil. Bytes outside ASCII are
/// decided by character in [`name_end`].
const NAME_BYTE: [bool; 256] = {
    let mut table = [false; 256];
    let mut byte = 0usize;
    while byte < 128 {
        let b = byte as u8;
        table[byte] = b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$' | b'-');
        byte += 1;
    }
    table
};

/// The end of the name that starts at `from`, and its hash.
#[inline]
fn name_end(text: &str, from: usize) -> (usize, u32) {
    let bytes = text.as_bytes();
    let mut end = from;
    let mut hash = HASH_START;
    while let Some(&byte) = bytes.get(end) {
        if NAME_BYTE[usize::from(byte)] {
            hash = hash_byte(hash, byte);
            end += 1;
        } else if byte >= 0x80 {
            let c = text[end..].chars().next().expect("a character starts here");
            if !c.is_alphanumeric() {
                break;
            }
            for &byte in &bytes[end..end + c.len_utf8()] {
                hash = hash_byte(hash, byte);
            }
            end += c.len_utf8();
        } else {
            break;
        }
    }
    (end, hash)
}

/// A function's text and the form of each of its lines.
pub(crate) struct Body {
    buf: String,
    names: Names,
    mentions: Vec<Mention>,
    lines: Vec<Line>,
}

impl Body {
    pub(crate) fn parse(ir: String) -> Self {
        let mut names = Names::with_capacity(ir.len() / 64);
        let mut mentions = Vec::with_capacity(ir.len() / 16);
        let mut lines = Vec::with_capacity(ir.len() / 32);
        parse_lines(&ir, 0, &mut names, &mut mentions, &mut lines);
        Body {
            buf: ir,
            names,
            mentions,
            lines,
        }
    }

    pub(crate) fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The local `%name`, if the body mentions or labels it.
    #[cfg(test)]
    pub(crate) fn find(&self, name: &str) -> Option<Name> {
        let name = name.strip_prefix('%')?;
        (0..self.name_count() as u32)
            .map(Name)
            .find(|&id| self.name(id) == name)
    }

    /// How many names there are: the length of a per-name vector.
    pub(crate) fn name_count(&self) -> usize {
        self.names.spans.len()
    }

    pub(crate) fn str(&self, span: Span) -> &str {
        &self.buf[span.start as usize..span.end as usize]
    }

    pub(crate) fn text(&self, line: &Line) -> &str {
        self.str(line.text)
    }

    /// `name` without a local's `%`, with a global's `@`.
    pub(crate) fn name(&self, name: Name) -> &str {
        self.str(self.names.spans[name.index()])
    }

    /// `name` without the `@` when it is a global.
    pub(crate) fn global(&self, name: Name) -> Option<&str> {
        self.name(name).strip_prefix('@')
    }

    pub(crate) fn mentions(&self, line: &Line) -> &[Mention] {
        &self.mentions[line.mentions.start as usize..line.mentions.end as usize]
    }

    /// The branch targets on `line`: its `label %name` operands.
    pub(crate) fn targets<'b>(&'b self, line: &'b Line) -> impl Iterator<Item = Name> + 'b {
        let text = self.text(line).as_bytes();
        self.mentions(line)
            .iter()
            .filter(move |m| text[..m.at as usize].ends_with(b"label "))
            .map(|m| m.name)
    }

    /// Replace lines in one walk: `edit` gets each line and either keeps it
    /// or pushes what stands in its place.
    pub(crate) fn rewrite(&mut self, mut edit: impl FnMut(&mut Edit<'_>, usize, Line)) {
        let old = std::mem::take(&mut self.lines);
        let mut out = Edit {
            lines: Vec::with_capacity(old.len() + old.len() / 2),
            body: self,
        };
        for (i, line) in old.iter().enumerate() {
            edit(&mut out, i, *line);
        }
        let lines = out.lines;
        self.lines = lines;
    }

    /// The text of the lines as they are now.
    pub(crate) fn into_text(self) -> String {
        let len = self.lines.iter().map(|l| l.text.end - l.text.start + 1);
        let mut out = String::with_capacity(len.map(|n| n as usize).sum());
        // Lines that still stand next to each other are copied in one piece.
        let mut run: Option<Span> = None;
        for line in &self.lines {
            match &mut run {
                Some(run) if line.text.start == run.end + 1 => run.end = line.text.end,
                _ => {
                    if let Some(run) = run {
                        out.push_str(self.str(run));
                        out.push('\n');
                    }
                    run = Some(line.text);
                }
            }
        }
        if let Some(run) = run {
            out.push_str(self.str(run));
            out.push('\n');
        }
        out
    }
}

/// The lines a [`Body::rewrite`] has produced so far.
pub(crate) struct Edit<'b> {
    body: &'b mut Body,
    lines: Vec<Line>,
}

impl Edit<'_> {
    pub(crate) fn body(&self) -> &Body {
        self.body
    }

    pub(crate) fn keep(&mut self, line: Line) {
        self.lines.push(line);
    }

    /// Append `text`, one or more lines that each end in a newline.
    pub(crate) fn push(&mut self, text: &str) {
        let from = self.body.buf.len();
        self.body.buf.push_str(text);
        parse_lines(
            &self.body.buf,
            from,
            &mut self.body.names,
            &mut self.body.mentions,
            &mut self.lines,
        );
    }

    /// `line` with the leaf mark at offset `at`.
    pub(crate) fn push_leaf_marked(&mut self, line: Line, at: u32) {
        let text = self.body.text(&line);
        let (head, tail) = text.split_at(at as usize);
        let marked = [head, GC_LEAF, tail, "\n"].concat();
        self.push(&marked);
    }
}

/// Split `buf[from..]` into lines and parse each: one walk that stops at
/// every newline and every `%`.
fn parse_lines(
    buf: &str,
    from: usize,
    names: &mut Names,
    mentions: &mut Vec<Mention>,
    lines: &mut Vec<Line>,
) {
    assert!(
        buf.len() < FREE as usize,
        "a function's text exceeds the 4 GiB its line index can address"
    );
    let bytes = buf.as_bytes();
    let mut start = from;
    let mut first = mentions.len();
    let mut finish =
        |start: usize, end: usize, first: usize, names: &mut Names, mentions: &[Mention]| {
            let end = if end > start && bytes[end - 1] == b'\r' {
                end - 1
            } else {
                end
            };
            let (result, op) = Parser {
                buf,
                start,
                text: &buf[start..end],
                names,
                mentions: &mentions[first..],
            }
            .line();
            lines.push(Line {
                text: Span {
                    start: start as u32,
                    end: end as u32,
                },
                result,
                op,
                mentions: Span {
                    start: first as u32,
                    end: mentions.len() as u32,
                },
            });
        };
    for at in memchr::memchr2_iter(b'\n', b'%', &bytes[from..]) {
        let at = from + at;
        if bytes[at] == b'%' {
            let (end, hash) = name_end(buf, at + 1);
            let span = Span {
                start: at as u32 + 1,
                end: end as u32,
            };
            mentions.push(Mention {
                name: names.intern(bytes, span, hash),
                at: (at - start) as u32,
            });
        } else {
            finish(start, at, first, names, mentions);
            start = at + 1;
            first = mentions.len();
        }
    }
    if start < bytes.len() {
        finish(start, bytes.len(), first, names, mentions);
    }
}

/// The parser of one line, whose locals are already named.
struct Parser<'p> {
    buf: &'p str,
    start: usize,
    text: &'p str,
    names: &'p mut Names,
    mentions: &'p [Mention],
}

impl Parser<'_> {
    fn line(&mut self) -> (Option<Name>, Op) {
        let text = self.text;
        let Some(&head) = text.as_bytes().first() else {
            return (None, Op::Other);
        };
        if !matches!(head, b' ' | b'\t') {
            if let Some(op) = self.label() {
                return (None, op);
            }
        }
        let trimmed = text.trim_start();
        let at = text.len() - trimmed.len();
        if !trimmed.starts_with('%') {
            return (None, self.effect(at));
        }
        // `%name = operation`: the first mention is the result.
        let first = self.mentions[0];
        let end = at + 1 + self.len(first.name);
        if let Some(rest) = text[end..].strip_prefix(" = ") {
            return (Some(first.name), self.value(text.len() - rest.len()));
        }
        // A quoted or oddly spaced result: only a call matters.
        match trimmed.split_once('=') {
            Some((_, rest)) => {
                let rest = rest.trim_start();
                (None, self.call(text.len() - rest.len()))
            }
            None => (None, Op::Other),
        }
    }

    fn len(&self, name: Name) -> usize {
        let span = self.names.spans[name.index()];
        (span.end - span.start) as usize
    }

    fn intern(&mut self, from: usize, to: usize) -> Name {
        let hash = self.text.as_bytes()[from..to]
            .iter()
            .fold(HASH_START, |hash, &byte| hash_byte(hash, byte));
        let span = self.span(from, to);
        self.names.intern(self.buf.as_bytes(), span, hash)
    }

    fn span(&self, from: usize, to: usize) -> Span {
        Span {
            start: (self.start + from) as u32,
            end: (self.start + to) as u32,
        }
    }

    /// The local that is exactly `text[from..to]`.
    fn local(&self, from: usize, to: usize) -> Option<Name> {
        if self.text.as_bytes().get(from) != Some(&b'%') {
            return None;
        }
        let mention = self.mentions.iter().find(|m| m.at as usize == from)?;
        (from + 1 + self.len(mention.name) == to).then_some(mention.name)
    }

    /// The local or global that is exactly `text[from..to]`.
    fn pointer(&mut self, from: usize, to: usize) -> Option<Name> {
        match self.text.as_bytes().get(from)? {
            b'%' => self.local(from, to),
            b'@' if !self.text.as_bytes()[from..to]
                .iter()
                .any(|b| matches!(b, b' ' | b',')) =>
            {
                Some(self.intern(from, to))
            }
            _ => None,
        }
    }

    fn label(&mut self) -> Option<Op> {
        let head = self.text.split(';').next()?.trim_end();
        let name = head.strip_suffix(':')?;
        if name.is_empty() || !name.bytes().all(|b| NAME_BYTE[usize::from(b)]) {
            return None;
        }
        Some(Op::Label {
            name: self.intern(0, name.len()),
            bare: head.len() == self.text.len(),
        })
    }

    /// An instruction without a result, at `at`.
    fn effect(&mut self, at: usize) -> Op {
        let rest = &self.text[at..];
        if let Some(rest) = rest.strip_prefix("store ") {
            return self.store(self.text.len() - rest.len());
        }
        if let Some(op) = self.directive(rest) {
            return op;
        }
        self.call(at)
    }

    /// An instruction with a result; its operation starts at `at`.
    fn value(&mut self, at: usize) -> Op {
        let text = self.text;
        let len = text.len();
        let rest = &text[at..];
        match rest.as_bytes().first() {
            Some(b'l') => {
                if let Some(rest) = rest.strip_prefix("load ") {
                    let (ty, rest) = value_type(rest);
                    if ty != Ty::Other {
                        if let Some(ptr) = rest.strip_prefix(", ptr ") {
                            if let Some(ptr) = self.pointer(len - ptr.len(), len) {
                                return Op::Load { ty, ptr };
                            }
                        }
                    }
                } else if rest.trim_end() == "landingpad { ptr, i32 } catch ptr null" {
                    return Op::CatchAllPad;
                }
                Op::Other
            }
            Some(b'a') => match rest {
                "alloca i64" => Op::Alloca(Ty::I64),
                "alloca double" => Op::Alloca(Ty::Double),
                _ => {
                    let (and, operands) = if let Some(rest) = rest.strip_prefix("and i64 ") {
                        (true, rest)
                    } else if let Some(rest) = rest.strip_prefix("add i64 ") {
                        (false, rest)
                    } else {
                        return Op::Other;
                    };
                    let Some((lhs, rhs)) = operands.split_once(", ") else {
                        return Op::Other;
                    };
                    let from = len - operands.len();
                    match (self.local(from, from + lhs.len()), rhs.trim_end().parse()) {
                        (Some(lhs), Ok(rhs)) if and => Op::And { lhs, rhs },
                        (Some(lhs), Ok(rhs)) => Op::Add { lhs, rhs },
                        _ => Op::Other,
                    }
                }
            },
            Some(b'b') => {
                let (src, to, tail) = if let Some(rest) = rest.strip_prefix("bitcast i64 ") {
                    (rest, Ty::Double, " to double")
                } else if let Some(rest) = rest.strip_prefix("bitcast double ") {
                    (rest, Ty::I64, " to i64")
                } else {
                    return Op::Other;
                };
                match src.strip_suffix(tail) {
                    Some(_) => self
                        .local(len - src.len(), len - tail.len())
                        .map_or(Op::Other, |src| Op::WordCast { to, src }),
                    None => Op::Other,
                }
            }
            Some(b'p') if rest.starts_with("phi ") => Op::Phi,
            Some(b'c' | b't' | b'm' | b'n' | b'i') => self.root_edge(rest).unwrap_or_else(|| {
                // Not a box or a launder: an ordinary call, or no call.
                self.call(at)
            }),
            _ => Op::Other,
        }
    }

    /// The two identities the root lowering itself writes.
    fn root_edge(&self, rest: &str) -> Option<Op> {
        use super::precise_roots::{ROOT_BOX, ROOT_RELOAD_LAUNDER};
        let len = self.text.len();
        if let Some(operand) = rest.strip_prefix(ROOT_BOX) {
            let bits = operand
                .strip_prefix("(i64 ")?
                .strip_suffix(") nounwind \"gc-leaf-function\"")?;
            let from = len - operand.len() + "(i64 ".len();
            let bits = self.local(from, from + bits.len())?;
            return Some(Op::RootBox { bits });
        }
        let operand = rest.strip_prefix(ROOT_RELOAD_LAUNDER)?;
        let root = operand
            .strip_prefix("(ptr addrspace(1) ")?
            .strip_suffix(") \"gc-leaf-function\"")?;
        let from = len - operand.len() + "(ptr addrspace(1) ".len();
        let root = self.local(from, from + root.len())?;
        Some(Op::Launder { root })
    }

    /// `T V, ptr P` at `at`.
    fn store(&mut self, at: usize) -> Op {
        let text = self.text;
        let operands = &text[at..];
        // `P` holds no space, so it is what follows the last one.
        let Some(space) = memchr::memrchr(b' ', operands.as_bytes()) else {
            return Op::Other;
        };
        let Some(value) = operands[..=space].strip_suffix(", ptr ") else {
            return Op::Other;
        };
        let Some(ptr) = self.pointer(at + space + 1, text.len()) else {
            return Op::Other;
        };
        let (ty, rest) = value_type(value);
        // The value follows the type to the end of `value`.
        let to = at + value.trim_end().len();
        let from = to.min(at + value.len() - rest.trim_start().len());
        Op::Store {
            ty,
            value: self.span(from, to),
            local: self.local(from, to),
            ptr,
        }
    }

    /// The native-roots directives, `None` for every other line.
    fn directive(&mut self, rest: &str) -> Option<Op> {
        let call = rest.strip_prefix("call void @js_shadow_slot_")?;
        debug_assert!(
            crate::gc_call_effects::site_never_cold(SHADOW_SLOT_BIND)
                && crate::gc_call_effects::site_never_cold(SHADOW_SLOT_SET),
            "a root directive may be emitted with `cold`"
        );
        // Both directives are `js_shadow_slot_` and the operation.
        let args = |name: &str| {
            call.strip_prefix(&name["js_shadow_slot_".len()..])?
                .strip_prefix("(i32 ")?
                .trim_end()
                .strip_suffix(')')
        };
        if let Some(args) = args(SHADOW_SLOT_BIND) {
            let (slot, ptr) = args.split_once(", ptr ")?;
            let from = ptr.as_ptr() as usize - self.text.as_ptr() as usize;
            return Some(Op::ShadowBind {
                slot: slot.parse().ok()?,
                ptr: self.pointer(from, from + ptr.len())?,
            });
        }
        let (slot, _) = args(SHADOW_SLOT_SET)?.split_once(", i64 ")?;
        slot.parse::<u32>().ok()?;
        Some(Op::ShadowSet)
    }

    /// The call or invoke whose operation starts at `at`, or `Other`.
    fn call(&mut self, at: usize) -> Op {
        let text = self.text;
        let rest = &text[at..];
        let (invoke, fixed_tail, target) = if let Some(rest) = rest.strip_prefix("call ") {
            (false, false, rest)
        } else if let Some(rest) = rest.strip_prefix("invoke ") {
            (true, false, rest)
        } else if let Some(rest) = rest.strip_prefix("tail call ") {
            (false, false, rest)
        } else if let Some(rest) = rest
            .strip_prefix("musttail call ")
            .or_else(|| rest.strip_prefix("notail call "))
        {
            (false, true, rest)
        } else {
            return Op::Other;
        };
        let mut site = Site {
            callee: None,
            args_end: None,
            end: text.len() as u32,
            invoke,
            fixed_tail,
            asm: false,
            leaf: false,
            bare: false,
            plain_type: true,
        };
        let from = text.len() - target.len();
        let bytes = text.as_bytes();
        // The first `@name(` or `%name(` is the callee: a return type can
        // hold a parenthesis, and an argument can name a function.
        let mut i = from;
        let mut open = None;
        while i < bytes.len() {
            match bytes[i] {
                b'@' | b'%' => {
                    let start = i;
                    i += 1;
                    while i < bytes.len() && NAME_BYTE[usize::from(bytes[i])] {
                        i += 1;
                    }
                    if i > start + 1 && bytes.get(i) == Some(&b'(') {
                        if bytes[start] == b'@' {
                            site.callee = Some(self.intern(start, i));
                        }
                        open = Some(i);
                        break;
                    }
                }
                b'a' if i > from && bytes[i - 1] == b' ' && bytes[i..].starts_with(b"asm ") => {
                    site.asm = true;
                    break;
                }
                b'(' => {
                    site.plain_type = false;
                    i += 1;
                }
                _ => i += 1,
            }
        }
        // What can carry an attribute starts behind the argument list.
        let close = open.and_then(|open| closing_paren(bytes, open));
        let tail = close.map_or(from, |close| close + 1);
        if invoke {
            match text[tail..].rfind(" to label %") {
                Some(edges) => site.end = (tail + edges) as u32,
                None => return Op::Call(site),
            }
        }
        let attributes = &text[tail..site.end as usize];
        site.leaf = text[tail..].contains(GC_LEAF.trim_start());
        site.bare = match close {
            Some(_) if attributes.is_empty() || attributes == COLD_SITE => true,
            _ => crate::gc_call_effects::before_cold_site(attributes).ends_with(')'),
        };
        site.args_end =
            close.map(|close| crate::gc_call_effects::call_site_end(text, close) as u32);
        Op::Call(site)
    }
}

/// The type at the start of `text`, and what follows it.
fn value_type(text: &str) -> (Ty, &str) {
    for (spelled, ty) in [
        ("double", Ty::Double),
        ("i64", Ty::I64),
        ("ptr addrspace(1)", Ty::Root),
    ] {
        if let Some(rest) = text.strip_prefix(spelled) {
            return (ty, rest);
        }
    }
    let end = text.find(' ').unwrap_or(text.len());
    (Ty::Other, &text[end..])
}

/// The parenthesis that closes the one at `open`; quoted text is skipped.
fn closing_paren(text: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut quoted = false;
    let mut i = open;
    while i < text.len() {
        match text[i] {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            _ if quoted => {}
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
#[path = "ir_line_tests.rs"]
mod tests;
