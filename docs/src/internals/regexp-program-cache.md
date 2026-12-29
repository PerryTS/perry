# RegExp programs and their cache

How a regular expression is compiled, shared and kept across collections. Read this before you
change `crates/perry-runtime/src/regex/`. Which programs contain the Unicode tables is a subject of
its own: [Unicode tables for RegExp](regex-unicode-selection.md).

All patterns use one engine, Perex. The syntax is checked when the RegExp is created, so a wrong
pattern throws there and not at the first search.

## The cache

`perex_cache.rs` keeps compiled programs by source and flags (`ig` and `gi` are the same). The first
lookup compares the address of the source string and reads no text. If that misses, it hashes the
text and compares it in full. Each RegExp still has its own source, flags and `lastIndex`.

- It holds at most 512 entries and 32 MiB, and drops the one that was unused for longest. A larger
  program works, but only its RegExp keeps it.
- Sources and programs in it are GC roots. After a move, the index by address is built again.
- A source in the cache is marked as shared, so that an append cannot change it in place.
- The scanner is registered with the first entry. A program without RegExp pays nothing.

## Searching

- A program's words are checked once. A `ProgramWitness` beside them records this, also for other
  RegExps that share the program.
- Each operation roots its own program, so a search survives eviction, a collection, and a callback
  that compiles the RegExp again. No borrowed slice of a program lives across a safepoint.
- `split`, `replace` and `match` search many times. They keep their bindings (`perex_api::Reuse`)
  after checking that the receiver and the program are the same.
- A table of four entries remembers positions in strings that are not ASCII, by address, lengths and
  heap generation. It keeps nothing alive.

**The fast path** skips the protocol of the language (`exec`, `flags`, `Symbol.replace`) only while
nobody can observe the difference. Its guard holds shapes, field positions and epochs, and no heap
address. An override of any of these methods, or an own property on the RegExp, takes the ordinary
path.

## Measuring

`PERRY_REGEX_DIAG=1` prints how often patterns were compiled, found and searched. Set it while
compiling and while running: only a program compiled with it contains the counters, and another one
stops at start. It reads the source texts, so do not measure time with it. `PERRY_GC_CENSUS` shows
the memory of the cache itself as `regex.program_cache`.
