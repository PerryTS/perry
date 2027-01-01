//! String literal pool. Executables emit complete immutable string objects in
//! the code image; boxed handles are preinitialized where the target linker
//! supports their tagged relocations, and initialized once at startup on Mach-O.
//! Short literals coalesce at link time by their complete byte spelling; use
//! sites remain one handle load. Unloadable output retains owned materialization
//! so escaping strings survive dlclose.
//! Static dispatch descriptors point at separate image keys, preserving their
//! existing interned-key eligibility without using the dynamic weak cache.

use std::collections::HashMap;

#[derive(Default)]
struct StringIds {
    utf8: Option<u32>,
    wtf8: Option<u32>,
}

pub struct StringPool {
    /// Module symbol prefix used in every emitted global name. Set at
    /// construction time so the pool's `bytes_global`/`handle_global`
    /// names match what `emit_string_pool` generates and the codegen
    /// use sites can reference them directly.
    module_prefix: String,
    /// Immutable graph callback owner, set once before lowering. Launch sites
    /// share the symbol even when their local string pool belongs to another
    /// module. Defaults to this module for graph-free direct codegen callers.
    thread_literal_callback_prefix: String,
    /// Byte spelling and encoding → interned index. Identical literals
    /// with the same encoding share an entry.
    /// The `N` of every entry's `.str.N.*` symbols.
    names: ContentNames,
    interned: HashMap<Vec<u8>, StringIds>,
    /// Ordered list of unique entries; the index in this Vec is the
    /// interned index referenced by `interned`.
    entries: Vec<StringEntry>,
    /// Module-wide names for TDZ-capable bindings, including outer bindings
    /// read from closure bodies. Kept separately from per-function aliases.
    pub(crate) tdz_binding_names: HashMap<u32, String>,
    /// Every binding whose cell a `PreallocateTdzBoxes` seeds with the
    /// dead-zone sentinel (`codegen::tdz_names`). Only these cells can hold
    /// it; a read of any other cell needs no dead-zone test.
    pub(crate) tdz_seeded: std::collections::HashSet<u32>,
    /// File-level variables that a closure given to a perry/thread primitive may
    /// read in place: each holds an immediate, a leaf with a transfer plan or a
    /// SharedArrayBuffer.
    pub(crate) thread_readable: std::collections::HashSet<u32>,
    /// The module locals `__perry_prepare_literals_<prefix>` initializes with
    /// their function before any module body runs
    /// (`perry_hir::Module::link_time_function_bindings`): local id to
    /// `(function id, global, value wrapper)`. The declaration `Let` of such a
    /// binding stores nothing.
    pub(crate) link_function_bindings: HashMap<u32, (u32, String, String)>,
    /// #5247: source-location context for the dynamic call-dispatch throw
    /// path. Set once per module after construction (only when the CLI
    /// `--debug-symbols` flag is on). `None` in the default build so codegen
    /// emits no per-call `js_set_call_location` overhead. When `Some`,
    /// carries `(module_file_path, module_source)` so the call-lowering site
    /// can resolve a `Call.byte_offset` to a `file:line`.
    debug_location_ctx: Option<(String, String)>,
    /// #5247 (CJS-wrap coordinate skew): newlines the wrapper prefix added
    /// before the original body in `debug_location_ctx`'s (wrapped) source.
    /// `call_location_for` subtracts this from the wrapped line number to
    /// recover the original-source line. `0` for non-wrapped modules.
    debug_source_line_offset: u32,
    /// #5247: the byte offset of the `Expr::Call` currently being lowered,
    /// recorded by the call dispatcher and consumed at the dynamic
    /// method-dispatch emission site (after the call's arguments — which may
    /// themselves be nested calls that overwrite this — have been lowered) so
    /// the `js_set_call_location` is emitted with the *outer* call's offset
    /// immediately before the throwing dispatch. `0` = none.
    pending_call_offset: std::cell::Cell<u32>,
    /// The callee text (`o.a.b`) of the `Expr::Call` being lowered, which its
    /// out-of-line runtime entries pass for the not-a-function TypeError.
    /// `lower_expr` clears it for every subexpression, so only the call's own
    /// dispatch reads it, never a dispatch inside its receiver or arguments.
    pending_callee_text: std::cell::RefCell<Option<Box<str>>>,
    /// The expression that a temporary of the iteration lowering holds, by
    /// local id, for the not-iterable TypeError.
    iterated_texts: std::cell::RefCell<std::collections::HashMap<u32, Box<str>>>,
    /// Whether this module's literals are image-resident string objects
    /// (`output_type` not `dylib`/`staticlib`); see `string_pool.rs`.
    image_literals: bool,
}

pub struct StringEntry {
    pub idx: u32,
    pub value: String,
    pub byte_len: usize,
    pub(crate) bytes: Vec<u8>,
    /// LLVM IR escaped form, e.g. `c"hello\00"`. Already includes the
    /// trailing null terminator and the surrounding `c"…"`.
    pub escaped_ir: String,
    /// Symbol name of the `.rodata` byte array (`.str.N.bytes`).
    pub bytes_global: String,
    /// Symbol name of the handle global (`.str.N.handle`); preinitialized where supported, otherwise set at runtime.
    pub handle_global: String,
    /// Symbol name of the immutable static-dispatch descriptor
    /// (`.str.N.dispatch`). Property/method by-id ABIs use this instead of
    /// smuggling the GC-backed `handle_global` string pointer across
    /// `perry/thread` arena boundaries.
    pub dispatch_global: String,
    /// Precomputed FNV-1a content hash carried by the dispatch descriptor.
    pub dispatch_hash: u64,
    /// Whether codegen emitted a `*_by_id` use for this entry. Ordinary string
    /// literals do not need a descriptor in the final object.
    pub dispatch_used: bool,
    /// true = bytes contain WTF-8 lone surrogates; use js_string_from_wtf8_bytes at init.
    pub is_wtf8: bool,
}

/// The `N` in a module's `.str.N` names: seven base-62 digits of the content's
/// hash. A literal keeps its name when others come and go, so a unit that
/// names it keeps its text. The hash decides no identity: the owner asks once
/// per distinct content, and a content whose digits another content holds
/// takes the next free ones, in the module's own order. The length is fixed,
/// so a name's share of the IR size estimates does not depend on the literal.
#[derive(Default)]
pub(crate) struct ContentNames {
    taken: std::collections::HashSet<u64>,
}

impl ContentNames {
    const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    const LEN: u32 = 7;

    pub(crate) fn name(&mut self, content_hash: u64) -> String {
        let space = 62u64.pow(Self::LEN);
        let mut number = content_hash % space;
        while !self.taken.insert(number) {
            number = (number + 1) % space;
        }
        (0..Self::LEN)
            .rev()
            .map(|at| Self::DIGITS[(number / 62u64.pow(at) % 62) as usize] as char)
            .collect()
    }
}

/// Is `name` (no `@`) the handle global of a pool entry: `<mod>_.str.<N>.handle`,
/// or `.str.<N>.handle` for a pool built without a module prefix?
///
/// Kept in step with `REWRITTEN_LOAD_RE`'s `strhandle` alternative in
/// `scripts/gc/gc_root_dominance_check.py`. Narrow on purpose: `@perry_global_*`
/// is a module-level variable the PROGRAM assigns, so re-reading it could
/// observe a later assignment instead of the value a call was given. That
/// population needs rooting, not reloading, and does not match.
pub(crate) fn is_string_handle_global(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(".handle") else {
        return false;
    };
    let content = match rest.strip_prefix(".str.") {
        Some(content) => content,
        None => match rest.rsplit_once("_.str.") {
            Some((module, content)) if !module.is_empty() => content,
            _ => return false,
        },
    };
    !content.is_empty() && content.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl StringPool {
    pub fn new() -> Self {
        Self::with_prefix(String::new())
    }

    /// Construct a pool whose emitted global names will be prefixed with
    /// `module_prefix`. The codegen passes the per-module prefix so that
    /// multiple modules in the same link can each have their own pool
    /// without colliding on `.str.0.handle` etc.
    pub fn with_prefix(module_prefix: String) -> Self {
        Self {
            thread_literal_callback_prefix: module_prefix.clone(),
            module_prefix,
            interned: HashMap::new(),
            names: ContentNames::default(),
            entries: Vec::new(),
            tdz_binding_names: HashMap::new(),
            tdz_seeded: std::collections::HashSet::new(),
            thread_readable: std::collections::HashSet::new(),
            link_function_bindings: HashMap::new(),
            debug_location_ctx: None,
            debug_source_line_offset: 0,
            pending_call_offset: std::cell::Cell::new(0),
            pending_callee_text: std::cell::RefCell::new(None),
            iterated_texts: Default::default(),
            image_literals: false,
        }
    }

    pub fn set_image_literals(&mut self, image_literals: bool) {
        self.image_literals = image_literals;
    }

    /// True when literals are image-resident (static header flags).
    pub fn image_literals(&self) -> bool {
        self.image_literals
    }

    pub fn module_prefix(&self) -> &str {
        &self.module_prefix
    }

    pub(crate) fn set_thread_literal_callback_prefix(&mut self, prefix: String) {
        self.thread_literal_callback_prefix = prefix;
    }

    pub(crate) fn thread_literal_callback_prefix(&self) -> &str {
        &self.thread_literal_callback_prefix
    }

    /// #5247: install the per-module source-location context (file path +
    /// source text) consulted by the dynamic call-dispatch lowering when the
    /// `--debug-symbols` flag is on. No-op otherwise (`ctx` is `None`).
    pub fn set_debug_location_ctx(&mut self, ctx: Option<(String, String)>) {
        self.debug_location_ctx = ctx;
    }

    /// #5247 (CJS-wrap coordinate skew): set the wrapper-prefix line count that
    /// `call_location_for` subtracts from the wrapped line number. `0` (the
    /// default) leaves resolution unchanged.
    pub fn set_debug_source_line_offset(&mut self, offset: u32) {
        self.debug_source_line_offset = offset;
    }

    /// #5247: true iff source-location tracking is active for this module
    /// (i.e. `--debug-symbols` installed a debug-location context). Lets the
    /// dispatch emission site skip all location work in the default build.
    pub fn debug_locations_enabled(&self) -> bool {
        self.debug_location_ctx.is_some()
    }

    /// #5247: record the byte offset of the call currently being lowered.
    pub fn set_pending_call_offset(&self, byte_offset: u32) {
        self.pending_call_offset.set(byte_offset);
    }

    /// #5247: the byte offset recorded by the most recent
    /// [`set_pending_call_offset`]. `0` when none.
    pub fn pending_call_offset(&self) -> u32 {
        self.pending_call_offset.get()
    }

    /// Make `text` the pending callee text, returning the one it replaces.
    pub(crate) fn replace_pending_callee_text(&self, text: Option<Box<str>>) -> Option<Box<str>> {
        self.pending_callee_text.replace(text)
    }

    /// The callee text of the call being lowered, if its HIR carries one.
    pub(crate) fn pending_callee_text(&self) -> Option<Box<str>> {
        self.pending_callee_text.borrow().clone()
    }

    /// The operand an out-of-line runtime entry takes for the pending callee
    /// text: the address of its NUL-terminated pool constant, or `null`.
    pub(crate) fn pending_callee_text_operand(&mut self) -> String {
        let Some(text) = self.pending_callee_text() else {
            return "null".to_string();
        };
        self.text_operand(&text)
    }

    /// The address of `text`'s NUL-terminated pool constant.
    pub(crate) fn text_operand(&mut self, text: &str) -> String {
        let idx = self.intern(text);
        format!("@{}", self.entry(idx).bytes_global)
    }

    pub(crate) fn note_iterated_text(&self, temporary: u32, text: Box<str>) {
        self.iterated_texts.borrow_mut().insert(temporary, text);
    }

    pub(crate) fn iterated_text(&self, temporary: u32) -> Option<Box<str>> {
        self.iterated_texts.borrow().get(&temporary).cloned()
    }

    /// #5247: resolve a `Call`'s source byte offset to `(file_path, line)`,
    /// where `line` is 1-based. Returns `None` when no debug-location context
    /// is installed (default build), the offset is `0` (synthesized call), or
    /// the offset is out of range. SWC's `BytePos` is 1-based, matching the
    /// `lower` crate's `current_module_source_slice`, so subtract 1.
    pub fn call_location_for(&self, byte_offset: u32) -> Option<(&str, u32)> {
        if byte_offset == 0 {
            return None;
        }
        let (file, src) = self.debug_location_ctx.as_ref()?;
        let offset = (byte_offset.saturating_sub(1)) as usize;
        if offset > src.len() {
            return None;
        }
        // 1-based line = 1 + count of newlines before the offset.
        let wrapped_line = 1 + src.as_bytes()[..offset]
            .iter()
            .filter(|&&b| b == b'\n')
            .count() as u32;
        // #5247 (CJS-wrap coordinate skew): `src` is the WRAPPED source for a
        // CommonJS module, so deduct the wrapper-prefix line count to recover
        // the original-source line. A wrapped line at or inside the preamble
        // (`wrapped_line <= offset`) has no original counterpart → no location.
        let line = if self.debug_source_line_offset == 0 {
            wrapped_line
        } else if wrapped_line > self.debug_source_line_offset {
            wrapped_line - self.debug_source_line_offset
        } else {
            return None;
        };
        Some((file.as_str(), line))
    }

    /// Intern a string literal. Returns the interned index, stable for the
    /// life of the pool. Identical strings collapse to the same index.
    pub fn intern(&mut self, value: &str) -> u32 {
        self.intern_hashed(value, fnv1a(value.as_bytes()))
    }

    /// The `.bytes`, `.handle` and `.dispatch` symbols of a new entry.
    fn symbols(&mut self, content_hash: u64) -> [String; 3] {
        let content = self.names.name(content_hash);
        let stem = if self.module_prefix.is_empty() {
            format!(".str.{content}")
        } else {
            format!("{}_.str.{content}", self.module_prefix)
        };
        ["bytes", "handle", "dispatch"].map(|role| format!("{stem}.{role}"))
    }

    fn intern_hashed(&mut self, value: &str, hash: u64) -> u32 {
        if let Some(idx) = self.interned.get(value.as_bytes()).and_then(|ids| ids.utf8) {
            return idx;
        }
        let idx = self.entries.len() as u32;
        let byte_len = value.len(); // UTF-8 byte length, what js_string_from_bytes expects
        let escaped_ir = escape_for_llvm_ir(value.as_bytes());
        let [bytes_global, handle_global, dispatch_global] = self.symbols(hash);
        let entry = StringEntry {
            idx,
            value: value.to_string(),
            byte_len,
            bytes: value.as_bytes().to_vec(),
            escaped_ir,
            bytes_global,
            handle_global,
            dispatch_global,
            dispatch_hash: hash,
            dispatch_used: false,
            is_wtf8: false,
        };
        self.entries.push(entry);
        self.interned
            .entry(value.as_bytes().to_vec())
            .or_default()
            .utf8 = Some(idx);
        idx
    }

    /// Intern a WTF-8 byte sequence (may contain lone surrogates).
    /// Encoding is part of the pool identity; diagnostic text cannot alias
    /// an ordinary string literal with the same spelling.
    pub fn intern_wtf8(&mut self, bytes: &[u8]) -> u32 {
        if let Some(idx) = self.interned.get(bytes).and_then(|ids| ids.wtf8) {
            return idx;
        }
        let key = format!("wtf8:{}", bytes.escape_ascii());
        let hash = fnv1a(bytes);
        let idx = self.entries.len() as u32;
        let byte_len = bytes.len();
        let escaped_ir = escape_for_llvm_ir(bytes);
        let [bytes_global, handle_global, dispatch_global] = self.symbols(hash);
        let entry = StringEntry {
            idx,
            value: key.clone(),
            byte_len,
            bytes: bytes.to_vec(),
            escaped_ir,
            bytes_global,
            handle_global,
            dispatch_global,
            dispatch_hash: hash,
            dispatch_used: false,
            is_wtf8: true,
        };
        self.entries.push(entry);
        self.interned.entry(bytes.to_vec()).or_default().wtf8 = Some(idx);
        idx
    }

    /// An entry for `value` that belongs to no pool, for data that needs only
    /// its image string.
    pub(crate) fn detached_entry(value: &str) -> StringEntry {
        let mut pool = StringPool::new();
        let idx = pool.intern(value);
        pool.entries.swap_remove(idx as usize)
    }

    pub fn entry(&self, idx: u32) -> &StringEntry {
        &self.entries[idx as usize]
    }

    /// The entry already interned under `value`, without interning it.
    ///
    /// O(1) through the UTF-8 half of the intern index. A WTF-8 entry's
    /// formatted diagnostic spelling is never an ordinary literal key.
    pub fn lookup(&self, value: &str) -> Option<&StringEntry> {
        self.interned
            .get(value.as_bytes())
            .and_then(|ids| ids.utf8)
            .map(|idx| &self.entries[idx as usize])
    }

    /// Mark an interned entry as a static property/method dispatch key and
    /// return the descriptor symbol codegen should tag into the by-id ABI.
    pub fn static_dispatch_global(&mut self, idx: u32) -> String {
        let entry = &mut self.entries[idx as usize];
        entry.dispatch_used = true;
        entry.dispatch_global.clone()
    }

    pub fn iter(&self) -> impl Iterator<Item = &StringEntry> {
        self.entries.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Emit the process-stable id consumed by the runtime's property/method by-id
/// ABIs. The id is a tagged pointer to an immutable
/// `{ byte_len, flags, hash, bytes }` descriptor in the compiled module's
/// read-only data, so it is safe to use from a `perry/thread` worker with an
/// independent GC arena.
pub(crate) fn emit_static_dispatch_id(
    block: &mut crate::block::LlBlock,
    dispatch_global: &str,
) -> String {
    let descriptor = block.ptrtoint(&format!("@{dispatch_global}"), crate::types::I64);
    block.or(
        crate::types::I64,
        &descriptor,
        &crate::nanbox::i64_literal(crate::nanbox::STATIC_DISPATCH_TAG),
    )
}

impl Default for StringPool {
    fn default() -> Self {
        Self::new()
    }
}

/// Encode a UTF-8 byte slice as an LLVM IR string literal: printable ASCII
/// passes through, everything else (including `"` and `\`) becomes `\xx`
/// hex escapes. The result includes the surrounding `c"…"` and the trailing
/// `\00` null terminator.
fn escape_for_llvm_ir(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() + 8);
    s.push_str("c\"");
    for &b in bytes {
        if (32..127).contains(&b) && b != b'"' && b != b'\\' {
            s.push(b as char);
        } else {
            s.push('\\');
            s.push_str(&format!("{:02X}", b));
        }
    }
    s.push_str("\\00\"");
    s
}

pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_from(0xcbf2_9ce4_8422_2325, bytes)
}

/// Continue the hash of what came before `bytes`.
pub(crate) fn fnv1a_from(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intern_dedupes_identical_strings() {
        let mut pool = StringPool::new();
        let a = pool.intern("hello");
        let b = pool.intern("hello");
        let c = pool.intern("world");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(pool.len(), 2);
    }

    #[test]
    fn entries_have_correct_byte_lengths() {
        let mut pool = StringPool::new();
        let idx = pool.intern("hello world");
        let e = pool.entry(idx);
        assert_eq!(e.byte_len, 11);
        let name = ContentNames::default().name(fnv1a(b"hello world"));
        assert_eq!(e.bytes_global, format!(".str.{name}.bytes"));
        assert_eq!(e.handle_global, format!(".str.{name}.handle"));
        assert_eq!(e.dispatch_global, format!(".str.{name}.dispatch"));
        assert!(is_string_handle_global(&e.handle_global));
        assert!(!e.dispatch_used);
    }

    #[test]
    fn entries_apply_module_prefix_to_dispatch_descriptors() {
        let mut pool = StringPool::with_prefix("worker".to_string());
        let idx = pool.intern("publish");
        let e = pool.entry(idx);
        let name = ContentNames::default().name(fnv1a(b"publish"));
        assert_eq!(e.bytes_global, format!("worker_.str.{name}.bytes"));
        assert_eq!(e.handle_global, format!("worker_.str.{name}.handle"));
        assert_eq!(e.dispatch_global, format!("worker_.str.{name}.dispatch"));
        assert!(is_string_handle_global(&e.handle_global));
    }

    #[test]
    fn dispatch_descriptors_are_opt_in_and_prehashed() {
        let mut pool = StringPool::new();
        let idx = pool.intern("publish");
        let global = pool.static_dispatch_global(idx);
        let e = pool.entry(idx);
        assert_eq!(global, e.dispatch_global);
        assert!(e.dispatch_used);
        assert_eq!(e.dispatch_hash, 0xe2bf_e841_1c47_2768);
    }

    #[test]
    fn escape_handles_quotes_backslashes_newlines() {
        let mut pool = StringPool::new();
        let idx = pool.intern("a\"b\\c\nd");
        let e = pool.entry(idx);
        // " (0x22) → \22, \ (0x5C) → \5C, \n (0x0A) → \0A, then \00 terminator
        assert_eq!(e.escaped_ir, "c\"a\\22b\\5Cc\\0Ad\\00\"");
        assert_eq!(e.byte_len, 7);
    }

    #[test]
    fn lookup_matches_linear_scan() {
        let mut pool = StringPool::new();
        for i in 0..64 {
            pool.intern(&format!("m{i}"));
        }
        pool.intern_wtf8(&[0xED, 0xA0, 0x80]);
        pool.intern("m7"); // duplicate: must not create a second entry
        let names: Vec<String> = pool
            .iter()
            .filter(|e| !e.is_wtf8)
            .map(|e| e.value.clone())
            .collect();
        for name in &names {
            let scanned = pool
                .iter()
                .find(|e| !e.is_wtf8 && &e.value == name)
                .map(|e| e.idx);
            assert_eq!(pool.lookup(name).map(|e| e.idx), scanned, "{name}");
        }
        let diagnostic = pool.entry(64).value.clone();
        assert!(pool.lookup(&diagnostic).is_none());
        let literal = pool.intern(&diagnostic);
        assert_eq!(pool.lookup(&diagnostic).map(|e| e.idx), Some(literal));
        assert!(!pool.entry(literal).is_wtf8);
        assert!(pool.lookup("absent").is_none());
        assert_eq!(pool.lookup("m63").map(|e| e.idx), Some(63));
    }

    #[test]
    fn empty_string_works() {
        let mut pool = StringPool::new();
        let idx = pool.intern("");
        assert_eq!(idx, 0);
        let e = pool.entry(idx);
        assert_eq!(e.byte_len, 0);
        assert_eq!(e.escaped_ir, "c\"\\00\"");
    }

    #[test]
    fn utf8_multibyte_byte_length_is_byte_count_not_char_count() {
        let mut pool = StringPool::new();
        // "héllo" — é is 2 bytes (0xC3 0xA9). Total: 6 bytes, 5 chars.
        let idx = pool.intern("héllo");
        let e = pool.entry(idx);
        assert_eq!(e.byte_len, 6);
    }

    // ───────────────────── #5247 byte→line mapping ─────────────────────
    // `call_location_for` takes an SWC `BytePos` (1-based), so byte offset N
    // refers to source index N-1. Line is 1-based (1 + newlines before it).

    fn pool_with_src(src: &str) -> StringPool {
        let mut p = StringPool::new();
        p.set_debug_location_ctx(Some(("foo.ts".to_string(), src.to_string())));
        p
    }

    #[test]
    fn call_location_none_without_debug_context() {
        // Default build: no context installed → never resolves a location.
        let p = StringPool::new();
        assert_eq!(p.call_location_for(5), None);
    }

    #[test]
    fn call_location_zero_offset_is_none() {
        // 0 sentinel (synthesized call) → no location.
        let p = pool_with_src("a\nb\nc");
        assert_eq!(p.call_location_for(0), None);
    }

    #[test]
    fn call_location_first_line() {
        // Offsets within the first line (before any '\n') → line 1.
        let p = pool_with_src("foo();\nbar();\n");
        // BytePos 1 = source index 0 ('f'); BytePos 6 = index 5 (')').
        assert_eq!(p.call_location_for(1), Some(("foo.ts", 1)));
        assert_eq!(p.call_location_for(6), Some(("foo.ts", 1)));
    }

    #[test]
    fn call_location_line_boundaries() {
        // "foo();\nbar();\nbaz();\n"
        //  index:0..5  '\n'=6  7..12 '\n'=13  14..19 '\n'=20
        let src = "foo();\nbar();\nbaz();\n";
        let p = pool_with_src(src);
        // BytePos for the '\n' itself (index 6 → BytePos 7) still counts as
        // line 1 (no newline strictly *before* it).
        assert_eq!(p.call_location_for(7), Some(("foo.ts", 1)));
        // First char of line 2 ('b' at index 7 → BytePos 8): one '\n' before.
        assert_eq!(p.call_location_for(8), Some(("foo.ts", 2)));
        // First char of line 3 ('b' at index 14 → BytePos 15): two '\n' before.
        assert_eq!(p.call_location_for(15), Some(("foo.ts", 3)));
    }

    #[test]
    fn call_location_last_line_and_out_of_range() {
        let src = "x\ny\nz"; // 5 bytes, 3 lines, no trailing newline
        let p = pool_with_src(src);
        // 'z' at index 4 → BytePos 5: two '\n' before → line 3.
        assert_eq!(p.call_location_for(5), Some(("foo.ts", 3)));
        // BytePos == len+1 (index == len): clamped, still line 3 (EOF after z).
        assert_eq!(p.call_location_for(6), Some(("foo.ts", 3)));
        // Far out of range → None.
        assert_eq!(p.call_location_for(100), None);
    }

    #[test]
    fn call_location_utf8_safe() {
        // Multi-byte chars before the call must not panic or miscount lines —
        // we count raw bytes, and the offsets are byte offsets, so slicing on
        // a byte boundary the compiler produced is always valid.
        // "café();\nx();" — "café();" is 8 bytes (é = 2), '\n' at index 8.
        let src = "café();\nx();";
        let p = pool_with_src(src);
        // 'x' is at byte index 9 (after "café();\n" = 9 bytes) → BytePos 10.
        assert_eq!(p.call_location_for(10), Some(("foo.ts", 2)));
        // A position inside line 1 → line 1.
        assert_eq!(p.call_location_for(2), Some(("foo.ts", 1)));
    }

    // ───────────── #5247 CJS-wrap coordinate skew correction ─────────────
    // For a CJS-wrapped module `src` is the WRAPPED text and offsets are in
    // wrapped coords. `set_debug_source_line_offset(N)` makes `call_location_for`
    // report `wrapped_line - N` so the location is in original-source coords.

    #[test]
    fn cjs_wrap_offset_subtracts_prefix_lines() {
        // Wrapped: 3 preamble lines, then the original body's two lines.
        //   line1: import _req_0 ...
        //   line2: const _cjs = (function() {
        //   line3:   /* preamble */
        //   line4:   foo();   <- original body line 1
        //   line5:   bar();   <- original body line 2
        let src = "import _req_0;\nconst _cjs = (function() {\n  // preamble\n  foo();\n  bar();\n";
        let mut p = pool_with_src(src);
        p.set_debug_source_line_offset(3);
        // 'f' of foo() is on wrapped line 4 → original line 1.
        let off_foo = (src.find("foo();").unwrap() + 1) as u32;
        assert_eq!(p.call_location_for(off_foo), Some(("foo.ts", 1)));
        // 'b' of bar() is on wrapped line 5 → original line 2.
        let off_bar = (src.find("bar();").unwrap() + 1) as u32;
        assert_eq!(p.call_location_for(off_bar), Some(("foo.ts", 2)));
    }

    #[test]
    fn cjs_wrap_offset_inside_preamble_is_none() {
        // An offset whose wrapped line is at/inside the prefix has no original
        // counterpart → no location (rather than a bogus negative/zero line).
        let src = "import _req_0;\nconst _cjs = (function() {\n  // preamble\n  foo();\n";
        let mut p = pool_with_src(src);
        p.set_debug_source_line_offset(3);
        // Offset on wrapped line 1 (the injected import) → None.
        assert_eq!(p.call_location_for(3), None);
        // Offset on wrapped line 3 (preamble, == prefix count) → None.
        let off_preamble = (src.find("// preamble").unwrap() + 1) as u32;
        assert_eq!(p.call_location_for(off_preamble), None);
    }

    #[test]
    fn zero_offset_leaves_lines_unchanged() {
        // Non-wrapped module (offset 0): line resolution is the raw wrapped line.
        let src = "foo();\nbar();\n";
        let mut p = pool_with_src(src);
        p.set_debug_source_line_offset(0);
        let off_bar = (src.find("bar();").unwrap() + 1) as u32;
        assert_eq!(p.call_location_for(off_bar), Some(("foo.ts", 2)));
    }
}

/// Immutable inputs for a worker's initially empty literal pool.
#[derive(Clone)]
pub(crate) struct CallableStringConfig {
    image_literals: bool,
    prefix: String,
    callback: String,
    tdz: HashMap<u32, String>,
    tdz_seeded: std::collections::HashSet<u32>,
    thread_readable: std::collections::HashSet<u32>,
    link_function_bindings: HashMap<u32, (u32, String, String)>,
    debug: Option<(String, String)>,
    line_offset: u32,
}
impl StringPool {
    pub(crate) fn callable_config(&self) -> CallableStringConfig {
        CallableStringConfig {
            image_literals: self.image_literals,
            prefix: self.module_prefix.clone(),
            callback: self.thread_literal_callback_prefix.clone(),
            tdz: self.tdz_binding_names.clone(),
            tdz_seeded: self.tdz_seeded.clone(),
            thread_readable: self.thread_readable.clone(),
            link_function_bindings: self.link_function_bindings.clone(),
            debug: self.debug_location_ctx.clone(),
            line_offset: self.debug_source_line_offset,
        }
    }
    pub(crate) fn merge_callable(&mut self, other: StringPool) -> HashMap<String, String> {
        let mut symbols = HashMap::new();
        for entry in other.entries {
            let idx = if entry.is_wtf8 {
                self.intern_wtf8(&entry.bytes)
            } else {
                self.intern(&entry.value)
            };
            let merged = &mut self.entries[idx as usize];
            merged.dispatch_used |= entry.dispatch_used;
            for (old, new) in [
                (entry.bytes_global, &merged.bytes_global),
                (entry.handle_global, &merged.handle_global),
                (entry.dispatch_global, &merged.dispatch_global),
            ] {
                symbols.insert(old, new.clone());
            }
        }
        symbols
    }
}
impl CallableStringConfig {
    pub(crate) fn pool(&self) -> StringPool {
        let mut pool = StringPool::with_prefix(self.prefix.clone());
        pool.image_literals = self.image_literals;
        pool.thread_literal_callback_prefix = self.callback.clone();
        pool.tdz_binding_names = self.tdz.clone();
        pool.tdz_seeded = self.tdz_seeded.clone();
        pool.thread_readable = self.thread_readable.clone();
        pool.link_function_bindings = self.link_function_bindings.clone();
        pool.debug_location_ctx = self.debug.clone();
        pool.debug_source_line_offset = self.line_offset;
        pool
    }
}

#[cfg(test)]
mod content_name_tests {
    use super::*;

    fn names(pool: &StringPool) -> Vec<(String, String)> {
        pool.iter()
            .map(|entry| (entry.value.clone(), entry.bytes_global.clone()))
            .collect()
    }

    #[test]
    fn a_new_literal_leaves_the_names_of_the_others() {
        let build = |values: &[&str]| {
            let mut pool = StringPool::with_prefix("m".to_string());
            for value in values {
                pool.intern(value);
            }
            names(&pool)
        };
        let before = build(&["a", "b", "c", "b"]);
        assert_eq!(before.len(), 3, "equal contents are one entry");
        let after = build(&["new", "a", "b", "c"]);
        for entry in &before {
            assert!(after.contains(entry), "{entry:?} not in {after:?}");
        }
    }

    #[test]
    fn an_equal_hash_is_not_an_equal_content() {
        let mut pool = StringPool::new();
        let a = pool.intern_hashed("a", 7);
        let b = pool.intern_hashed("b", 7);
        assert_ne!(a, b);
        assert_eq!(pool.entry(a).bytes_global, ".str.0000007.bytes");
        assert_eq!(pool.entry(b).bytes_global, ".str.0000008.bytes");
        assert_eq!(pool.entry(b).bytes, b"b");
        assert_eq!(pool.intern("a"), a);
        assert_eq!(pool.intern("b"), b);
        // The two encodings of the same bytes are two contents as well.
        let lone = pool.intern_wtf8(b"a");
        assert_ne!(pool.entry(lone).bytes_global, pool.entry(a).bytes_global);
    }
}

#[cfg(test)]
mod callable_pool_tests {
    use super::*;
    #[test]
    fn callable_pool_keeps_image_literal_policy() {
        for image in [false, true] {
            let mut pool = StringPool::new();
            pool.set_image_literals(image);
            assert_eq!(pool.callable_config().pool().image_literals(), image);
        }
    }

    #[test]
    fn callable_pool_merge_preserves_encoding_and_literal_bytes() {
        let bytes = [0xed, 0xa0, 0x80];
        let text = format!("wtf8:{}", bytes.escape_ascii());
        let mut serial = StringPool::new();
        let normal = serial.intern(&text);
        let lone = serial.intern_wtf8(&bytes);
        assert_ne!(
            normal, lone,
            "a literal spelling a WTF-8 debug key is independent"
        );
        assert_eq!(serial.entry(normal).bytes, text.as_bytes());
        assert_eq!(serial.entry(lone).bytes, bytes);
        let mut first = StringPool::new();
        first.intern(&text);
        let mut second = first.callable_config().pool();
        second.intern_wtf8(&bytes);
        first.merge_callable(second);
        assert_eq!(first.len(), serial.len());
        for i in 0..serial.len() as u32 {
            assert_eq!(first.entry(i).bytes, serial.entry(i).bytes);
            assert_eq!(first.entry(i).is_wtf8, serial.entry(i).is_wtf8);
        }
        let mut reverse = StringPool::new();
        let lone = reverse.intern_wtf8(&bytes);
        let normal = reverse.intern(&text);
        assert_ne!(lone, normal);
    }
}
