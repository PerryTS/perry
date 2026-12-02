//! Lookups in a Mach-O image's `__unwind_info` section, read in place.
//!
//! The section is the linker's own two-level index (mach-o/compact_unwind_encoding.h):
//! a sorted first-level array of pages, each page a sorted array of
//! (function, encoding) entries, and per first-level entry a sorted LSDA
//! array. The walker searches it where dyld mapped it, the way libunwind's
//! `UnwindCursor::getInfoFromCompactEncodingSection` does, so nothing of it
//! is copied: an image costs the few offsets below, whatever its size.
//!
//! The section comes from a loaded image and is untrusted: [`UnwindInfo::new`]
//! checks every table range the lookups read (header, tables, page headers,
//! page entry arrays, LSDA arrays; one pass over the pages, no per-function
//! work), and every read is bounds-checked again, so a malformed section
//! yields "no information" and never an out-of-range read.

/// One image's `__unwind_info`, with the ranges its lookups read.
#[derive(Clone, Copy)]
pub(crate) struct UnwindInfo<'a> {
    bytes: &'a [u8],
    /// The image's Mach-O header address; every offset in the section is
    /// relative to it.
    image_base: u64,
    /// (section offset, count) of the common encodings array.
    common: (usize, usize),
    /// (section offset, count) of the personality array (image-relative
    /// addresses of the GOT slots dyld binds to each personality).
    personalities: (usize, usize),
    /// Section offset of the first-level index, and its count of real
    /// entries (the trailing sentinel excluded).
    index: (usize, usize),
}

/// One second-level page.
#[derive(Clone, Copy)]
struct Page {
    /// Section offset of the entry array.
    entries: usize,
    count: usize,
    /// `None` for a regular page (8-byte (function, encoding) entries);
    /// for a compressed page, the first-level function offset its 24-bit
    /// entry offsets are relative to, and its local encodings array
    /// (section offset, count).
    compressed: Option<(u64, usize, usize)>,
}

const PAGE_REGULAR: u32 = 2;
const PAGE_COMPRESSED: u32 = 3;
const INDEX_ENTRY: usize = 12;
const LSDA_ENTRY: usize = 8;

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    Some(u16::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
}

/// Start of a `count` x `width` table at `offset`, if it lies inside the section.
fn table(len: usize, offset: usize, count: usize, width: usize) -> Option<usize> {
    let end = offset.checked_add(count.checked_mul(width)?)?;
    (end <= len).then_some(offset)
}

/// The number of leading indices in `0..n` for which `below` holds (`below`
/// is true on a prefix, then false): a binary search.
fn partition(n: usize, mut below: impl FnMut(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if below(mid) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

impl<'a> UnwindInfo<'a> {
    /// Check `bytes` (an image's `__unwind_info`, its Mach-O header at
    /// `image_base`). `None` when any range the lookups read is out of the
    /// section, the version is not 1, or no page holds an entry.
    // Only Mach-O images carry the section; ELF reads `.eh_frame_hdr`.
    #[cfg_attr(not(any(test, target_vendor = "apple")), allow(dead_code))]
    pub(crate) fn new(bytes: &'a [u8], image_base: u64) -> Option<Self> {
        if bytes.len() < 28 || read_u32(bytes, 0)? != 1 {
            return None;
        }
        let field = |at| read_u32(bytes, at).map(|v| v as usize);
        let common = (field(4)?, field(8)?);
        let personalities = (field(12)?, field(16)?);
        let (index_off, index_count) = (field(20)?, field(24)?);
        table(bytes.len(), common.0, common.1, 4)?;
        table(bytes.len(), personalities.0, personalities.1, 4)?;
        table(bytes.len(), index_off, index_count, INDEX_ENTRY)?;
        let info = UnwindInfo {
            bytes,
            image_base,
            common,
            personalities,
            index: (index_off, index_count.saturating_sub(1)),
        };
        let mut functions = 0usize;
        for i in 0..info.index.1 {
            info.lsda_array(i)?;
            functions = functions.saturating_add(info.page(i)?.count);
        }
        (functions > 0).then_some(info)
    }

    fn index_field(&self, i: usize, field: usize) -> Option<u32> {
        read_u32(
            self.bytes,
            self.index
                .0
                .checked_add(i.checked_mul(INDEX_ENTRY)?.checked_add(field)?)?,
        )
    }

    /// Image-relative offset of first-level entry `i`'s first function.
    fn first_function(&self, i: usize) -> Option<u64> {
        self.index_field(i, 0).map(u64::from)
    }

    /// Second-level page of first-level entry `i` (an entry without a page
    /// has no functions).
    fn page(&self, i: usize) -> Option<Page> {
        let len = self.bytes.len();
        let page = self.index_field(i, 4)? as usize;
        if page == 0 {
            return Some(Page {
                entries: 0,
                count: 0,
                compressed: None,
            });
        }
        let at = |field: usize| read_u16(self.bytes, page.checked_add(field)?).map(usize::from);
        match read_u32(self.bytes, page)? {
            PAGE_REGULAR => {
                table(len, page, 1, 8)?;
                let count = at(6)?;
                let entries = table(len, page.checked_add(at(4)?)?, count, 8)?;
                Some(Page {
                    entries,
                    count,
                    compressed: None,
                })
            }
            PAGE_COMPRESSED => {
                table(len, page, 1, 12)?;
                let count = at(6)?;
                let entries = table(len, page.checked_add(at(4)?)?, count, 4)?;
                let local_count = at(10)?;
                let local = table(len, page.checked_add(at(8)?)?, local_count, 4)?;
                Some(Page {
                    entries,
                    count,
                    compressed: Some((self.first_function(i)?, local, local_count)),
                })
            }
            _ => None,
        }
    }

    /// Image-relative offset of entry `k` of `page`.
    fn entry_offset(&self, page: &Page, k: usize) -> Option<u64> {
        match page.compressed {
            None => {
                read_u32(self.bytes, page.entries.checked_add(k.checked_mul(8)?)?).map(u64::from)
            }
            Some((base, _, _)) => {
                let raw = read_u32(self.bytes, page.entries.checked_add(k.checked_mul(4)?)?)?;
                base.checked_add(u64::from(raw & 0x00FF_FFFF))
            }
        }
    }

    /// Compact encoding of entry `k` of `page`.
    fn entry_encoding(&self, page: &Page, k: usize) -> Option<u32> {
        match page.compressed {
            None => read_u32(
                self.bytes,
                page.entries
                    .checked_add(k.checked_mul(8)?.checked_add(4)?)?,
            ),
            Some((_, local, local_count)) => {
                let raw = read_u32(self.bytes, page.entries.checked_add(k.checked_mul(4)?)?)?;
                let idx = (raw >> 24) as usize;
                let (array, at) = match idx.checked_sub(self.common.1) {
                    None => (self.common.0, idx),
                    Some(local_idx) if local_idx < local_count => (local, local_idx),
                    Some(_) => return None,
                };
                read_u32(self.bytes, array.checked_add(at.checked_mul(4)?)?)
            }
        }
    }

    /// Number of leading first-level entries whose first function starts at
    /// or below the image-relative offset `rel`.
    fn pages_at_or_below(&self, rel: u64) -> usize {
        partition(self.index.1, |i| {
            self.first_function(i).is_some_and(|f| f <= rel)
        })
    }

    /// The function covering `pc`, as (function address, compact encoding):
    /// the entry with the greatest start at or below `pc`.
    pub(crate) fn function_for(&self, pc: u64) -> Option<(u64, u32)> {
        let rel = pc.checked_sub(self.image_base)?;
        let mut i = self.pages_at_or_below(rel);
        // A page normally starts with its first-level function; if `pc`
        // lies before a page's first entry, the function covering it is the
        // last one of the nearest earlier page that has entries.
        while i > 0 {
            i -= 1;
            let page = self.page(i)?;
            let k = partition(page.count, |k| {
                self.entry_offset(&page, k).is_some_and(|f| f <= rel)
            });
            if let Some(k) = k.checked_sub(1) {
                let start = self.image_base.checked_add(self.entry_offset(&page, k)?)?;
                return Some((start, self.entry_encoding(&page, k)?));
            }
        }
        None
    }

    /// (section offset, count) of first-level entry `i`'s LSDA array: it
    /// runs to where the next entry's (the sentinel's, for the last) begins.
    fn lsda_array(&self, i: usize) -> Option<(usize, usize)> {
        let start = self.index_field(i, 8)? as usize;
        let len = (self.index_field(i.checked_add(1)?, 8)? as usize).checked_sub(start)?;
        if len % LSDA_ENTRY != 0 {
            return None;
        }
        let count = len / LSDA_ENTRY;
        Some((table(self.bytes.len(), start, count, LSDA_ENTRY)?, count))
    }

    /// The LSDA address of the function starting at `function`, if it has one.
    pub(crate) fn lsda_for(&self, function: u64) -> Option<u64> {
        let rel = function.checked_sub(self.image_base)?;
        let i = self.pages_at_or_below(rel).checked_sub(1)?;
        let (array, count) = self.lsda_array(i)?;
        let field = |k: usize, at: usize| {
            read_u32(
                self.bytes,
                array.checked_add(k.checked_mul(LSDA_ENTRY)?.checked_add(at)?)?,
            )
            .map(u64::from)
        };
        let k = partition(count, |k| field(k, 0).is_some_and(|f| f <= rel)).checked_sub(1)?;
        // The array is sparse: an entry belongs to this frame only if it
        // names this exact function.
        if field(k, 0)? != rel {
            return None;
        }
        self.image_base.checked_add(field(k, 4)?)
    }

    /// Address of the GOT slot of personality `index` as a compact encoding
    /// names it (one-based; 0 = none).
    pub(crate) fn personality_slot(&self, index: usize) -> Option<u64> {
        let idx = index.checked_sub(1)?;
        if idx >= self.personalities.1 {
            return None;
        }
        let rel = read_u32(
            self.bytes,
            self.personalities.0.checked_add(idx.checked_mul(4)?)?,
        )?;
        self.image_base.checked_add(u64::from(rel))
    }
}

#[cfg(test)]
#[path = "eh_unwind_info_tests.rs"]
mod tests;
