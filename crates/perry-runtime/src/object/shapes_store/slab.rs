use super::*;
use crate::codegen_abi::WordSplit;
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;

/// The commit view of a Region ([`flat::Region::commit_view`]), as
/// [`AGENT_COMMIT_TLS`] publishes it for this agent's.
pub(super) type CommitView = (
    std::cell::Cell<*const ()>,
    std::cell::Cell<usize>,
    std::cell::Cell<u32>,
);

impl ShapeSlab {
    /// A slab that publishes nothing (tests), of this target's word split.
    pub(in super::super) fn new() -> Self {
        Self::with_split()
    }

    /// The agent's slab: the one [`Self::agent_record`] reads. One per
    /// agent (the runtime state's shape table).
    pub(in super::super) fn new_agent() -> Self {
        let mut slab = Self::new();
        let image = crate::object::class_image::layout_image();
        crate::object::class_image::publish_agent_layout_image(image);
        // The dynamic base is one process-wide value; an image's static rows
        // lie below it, so images with different S never share a chunk row.
        assert!(
            image.static_rows <= DYNAMIC_BASE_ROWS,
            "layout image has more static rows than the process dynamic base"
        );
        slab.region
            .commit_static(image.static_rows as usize)
            .unwrap_or_else(|error| panic!("cannot commit the static shape rows: {error:?}"));
        slab.static_rows = image.static_rows;
        slab.next_row = image.static_rows;
        slab.row_bound = image.static_rows;
        slab.agent = true;
        slab.publish_dir();
        slab.protos.make_agent();
        slab
    }
}

impl<const GB: u32> ShapeSlab<GB> {
    /// A slab that publishes nothing (tests), minting words of `GB`
    /// generation bits.
    pub(in super::super) fn with_split() -> Self {
        ShapeSlab {
            pages: Vec::new(),
            dict_pages: Vec::new(),
            exotic_pages: Vec::new(),
            region: flat::Region::new(),
            static_rows: crate::codegen_abi::NATIVE_LAYOUT_ROWS,
            next_row: crate::codegen_abi::NATIVE_LAYOUT_ROWS,
            row_bound: crate::codegen_abi::NATIVE_LAYOUT_ROWS,
            chunks: OwnedChunks::new(),
            chunk_end: 0,
            len: 0,
            free_rows: Vec::new(),
            minted: 0,
            agent: false,
            protos: Default::default(),
        }
    }

    #[inline]
    pub(super) fn id_of(band: u8, index: usize) -> u32 {
        match band {
            0 => SHAPE_ID_BASE + index as u32,
            1 => SITE_SHAPE_ID_END + index as u32,
            _ => EXOTIC_SHAPE_ID_BASE + index as u32,
        }
    }

    #[inline]
    pub(super) fn dir(&self, band: u8) -> &Vec<Page> {
        match band {
            0 => &self.pages,
            1 => &self.dict_pages,
            _ => &self.exotic_pages,
        }
    }

    #[inline]
    pub(super) fn dir_mut(&mut self, band: u8) -> &mut Vec<Page> {
        match band {
            0 => &mut self.pages,
            1 => &mut self.dict_pages,
            _ => &mut self.exotic_pages,
        }
    }

    /// `(page, chunk within page, record within chunk)` of a slab index.
    #[inline(always)]
    pub(super) fn split(index: usize) -> (usize, usize, usize) {
        (
            index >> (CHUNK_SHIFT + PAGE_SHIFT),
            (index >> CHUNK_SHIFT) & PAGE_MASK,
            index & CHUNK_MASK,
        )
    }

    /// The cell `index` names in a directory of `len` pages at `pages`: two
    /// dependent loads after the directory bound check. A page past it is the shared
    /// empty page, and an absent page or chunk is the shared empty one.
    ///
    /// # Safety
    /// `pages` holds `len` live entries (or `len` is 0).
    #[inline(always)]
    pub(super) unsafe fn walk(pages: *const Page, len: usize, index: usize) -> *mut ShapeRecord {
        let (page, chunk, slot) = Self::split(index);
        if page >= len {
            return std::ptr::null_mut();
        }
        let page = (*pages.add(page)).0.as_ref();
        let chunk = page[chunk].0.as_ref();
        *chunk[slot].get()
    }

    /// Present records.
    #[inline]
    pub(in super::super) fn len(&self) -> usize {
        self.len
    }

    /// The record for `id`, or `None` when the id names no descriptor in this
    /// slab. The pointer stays valid until the record is removed; a removal
    /// only ever happens through the table's own retirement paths.
    #[inline]
    pub(in super::super) fn record_ptr(&self, id: ShapeId) -> Option<*mut ShapeRecord> {
        let (band, index) = locate(id.0);
        if band >= 3 {
            return None;
        }
        let dir = self.dir(band as u8);
        std::ptr::NonNull::new(unsafe { Self::walk(dir.as_ptr(), dir.len(), index) })
            .map(|p| p.as_ptr())
    }

    /// A copy of the record for `id`.
    #[inline]
    #[cfg(test)]
    pub(in super::super) fn get(&self, id: ShapeId) -> Option<ShapeRecord> {
        // SAFETY: `record_ptr` only returns a cell of a live chunk.
        self.record_ptr(id).map(|p| unsafe { *p })
    }

    /// Lift `id` to the by-value descriptor.
    #[inline]
    #[cfg(test)]
    pub(in super::super) fn lift(&self, id: ShapeId) -> Option<ShapeDescriptor> {
        // SAFETY: as in `get`.
        self.record_ptr(id).map(|p| unsafe { (*p).lift(p) })
    }

    /// Install `record` under `id`, allocating the page and chunk on first
    /// touch. Returns the record it replaced, if the id was already present.
    #[cfg(test)]
    pub(in super::super) fn insert(
        &mut self,
        id: ShapeId,
        record: ShapeRecord,
    ) -> Option<ShapeRecord> {
        // Identity-boundary compatibility. Receivers never enter here.
        if let Some(ptr) = self.record_ptr(id) {
            let previous = unsafe { *ptr };
            self.write_record(ptr, id.0, previous.layout_word, record);
            Some(previous)
        } else {
            self.publish_dynamic(id, record)
                .expect("shape publication failed");
            None
        }
    }

    /// The address of identity `proto_id`'s word in this agent, made if it
    /// has none yet; 0 for an identity without a word.
    #[inline(always)]
    pub(in super::super) fn identity_cell(&mut self, proto_id: u64) -> u64 {
        self.protos
            .identity_slot_ensure(proto_id)
            .map_or(0, |slot| slot as usize as u64)
    }

    #[inline(always)]
    pub(super) fn write_record(
        &mut self,
        ptr: *mut ShapeRecord,
        id: u32,
        word: LayoutWord,
        record: ShapeRecord,
    ) {
        let record = self.written(id, word, record);
        unsafe {
            *ptr = record;
        }
    }

    /// `record` as [`Self::write_record`] stores it under `id` and `word`:
    /// its prototype cell, presence, identity, and every fact derived from
    /// its key list.
    #[inline(always)]
    pub(in super::super) fn written(
        &mut self,
        id: u32,
        word: LayoutWord,
        mut record: ShapeRecord,
    ) -> ShapeRecord {
        #[cfg(test)]
        WRITTEN_CALLS.with(|calls| calls.set(calls.get() + 1));
        record.proto_cell = self.identity_cell(record.proto_id);
        record.set(RECORD_FLAG_PRESENT, true);
        record.shape_id = ShapeId(id);
        record.layout_word = word;
        record.refresh_positional();
        // SAFETY: the record's keys array is live while it is published.
        let facts = unsafe { list_facts_for(&record) };
        record.refresh_key_list_facts(&facts);
        record.refresh_runtime_base(word);
        record.probe = 0;
        unsafe {
            crate::object::layout_probe::mint_colour_masks(&mut record);
        }
        record
    }

    /// SEEDLINK S3: place a plain seed's record, written whole by its birth
    /// (`ShapeRecord::with_seed_row`), at its static `word` under `identity`:
    /// [`Self::publish_static`]'s checks and placement without
    /// [`Self::write_record`]'s derivations. An identity or row already
    /// present is refused (the seed then publishes as before).
    pub(in super::super) fn birth_static(
        &mut self,
        identity: ShapeId,
        word: LayoutWord,
        record: ShapeRecord,
    ) -> Result<PublishedShape, PublishError> {
        let row = Self::row_of(word);
        if row >= self.static_rows || Self::word_for(identity, row, 0, &record)? != word {
            return Err(PublishError::InvalidWord);
        }
        if self.record_ptr(identity).is_some() {
            return Err(PublishError::IdentityConflict);
        }
        let row = row as usize;
        let ptr = self.region.prepare(row)?;
        if unsafe { (*ptr).present() } {
            return Err(PublishError::RowConflict);
        }
        unsafe {
            *ptr = record;
        }
        self.place(row, identity, ptr);
        Ok(PublishedShape { identity, word })
    }

    /// R-STATIC-BAND S4.5 (R-RECORD-IMAGE): copy an adopted band's row
    /// record, written whole from the row, to its static `word` under
    /// `identity`: [`Self::birth_static`] without its checks. The band the
    /// primary adopted is the driver's: every row's word is its identity's
    /// static word and no identity or row is present before the rows are
    /// copied (verify mode runs `birth_static`'s checks on every row).
    ///
    /// # Safety
    /// `word` is a static row of `identity` that is not yet present, as the
    /// adopted band's rows are.
    #[inline(always)]
    pub(in super::super) unsafe fn copy_static(
        &mut self,
        identity: ShapeId,
        word: LayoutWord,
        record: ShapeRecord,
    ) -> Result<(), PublishError> {
        let row = Self::row_of(word) as usize;
        let ptr = self.region.prepare(row)?;
        *ptr = record;
        self.place(row, identity, ptr);
        Ok(())
    }

    /// R-ROW-IMAGE: copy an adopted band's image rows, the static rows
    /// `first..first + rows.len()` written whole by the driver, and place
    /// each present one under its identity: [`Self::copy_static`] for every
    /// row in one stride pass. A vacant (zero) image row leaves its static
    /// row as it is. The rows' placed count; `Err` for a span past the
    /// static prefix, or for a present image row whose static row already
    /// holds a record (a built-in's, written at table creation): one
    /// present-bit test per visited row, so release carries the proof. The
    /// rows before it stay copied; the caller aborts.
    ///
    /// # Safety
    /// Every present row is a static row of its identity, as the adopted
    /// band's rows are (verify mode checks them first,
    /// [`Self::static_rows_refused`]); that it is not yet present is checked here.
    pub(in super::super) unsafe fn copy_static_rows(
        &mut self,
        first: u32,
        rows: &[ShapeRecord],
    ) -> Result<u32, &'static str> {
        const PAST: &str = "the adopted band's image rows are past the static prefix";
        let end = (first as usize).checked_add(rows.len()).ok_or(PAST)?;
        if end > self.static_rows as usize {
            return Err(PAST);
        }
        let (mut placed, mut moved, mut resized) = (0u32, false, false);
        for (i, row) in rows.iter().enumerate() {
            if !row.present() {
                continue;
            }
            let at = first as usize + i;
            let ptr = self.region.prepare(at).map_err(|_| PAST)?;
            // A row already holding a record is a built-in's: never overwritten.
            if (*ptr).present() {
                return Err("an adopted band's image row lands on a present static row");
            }
            *ptr = *row;
            moved |= self.region.published(at);
            let (band, index) = locate(row.shape_id.0);
            let (page, chunk, slot) = Self::split(index);
            let dir = self.dir_mut(band as u8);
            if page >= dir.len() {
                dir.resize_with(page + 1, Slot::empty);
                resized = true;
            }
            *dir[page].owned_or_alloc()[chunk].owned_or_alloc()[slot].get_mut() = ptr;
            placed += 1;
        }
        self.len += placed as usize;
        if resized {
            self.publish_dir();
        } else if moved {
            self.publish_commit();
        }
        Ok(placed)
    }

    /// `PERRY_SEED_IMAGE_VERIFY`: [`Self::copy_static_rows`]'s premise for
    /// the image rows at `first`: a vacant row is all zero, and every present
    /// row lies at its word's row and passes [`Self::static_copy_refused`].
    pub(in super::super) fn static_rows_refused(
        &self,
        first: u32,
        rows: &[ShapeRecord],
    ) -> Option<&'static str> {
        for (i, row) in rows.iter().enumerate() {
            if !row.present() {
                if *row != ShapeRecord::EMPTY {
                    return Some("a vacant image row is not zero");
                }
                continue;
            }
            if Self::row_of(row.layout_word) as usize != first as usize + i {
                return Some("an image row is not at its word's row");
            }
            if let Some(what) = self.static_copy_refused(row.shape_id, row.layout_word, row) {
                return Some(what);
            }
        }
        None
    }

    /// `PERRY_SEED_IMAGE_VERIFY`: [`Self::birth_static`]'s checks for a row
    /// [`Self::copy_static`] is about to copy. `None`: the copy may proceed.
    pub(in super::super) fn static_copy_refused(
        &self,
        identity: ShapeId,
        word: LayoutWord,
        record: &ShapeRecord,
    ) -> Option<&'static str> {
        let row = Self::row_of(word);
        if row >= self.static_rows {
            return Some("the row is past the static prefix");
        }
        if Self::word_for(identity, row, 0, record).ok() != Some(word) {
            return Some("the word is not the identity's static word");
        }
        if self.record_ptr(identity).is_some() {
            return Some("the identity is already present");
        }
        let row = row as usize;
        // SAFETY: a committed row of the region is readable.
        if self.region.row_committed(row) && unsafe { (*self.region.base().add(row)).present() } {
            return Some("the row is already present");
        }
        None
    }

    pub(in super::super) fn publish_static(
        &mut self,
        identity: ShapeId,
        requested: LayoutWord,
        mut record: ShapeRecord,
    ) -> Result<PublishedShape, PublishError> {
        // A static word is generation 0: compiled code names it as an immediate.
        let row = Self::row_of(requested);
        if row >= self.static_rows || Self::word_for(identity, row, 0, &record)? != requested {
            return Err(PublishError::InvalidWord);
        }
        record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
        self.publish(identity, requested, record)
    }

    /// This agent's dynamic rows: `(fresh, free, minted, chunks, chunk
    /// space)`. `fresh` counts the chunk rows ever taken; a publication takes
    /// a freed row before a fresh one, so `fresh` is also the most rows ever
    /// in use at once, and `fresh - free` the rows in use now. `chunks` are
    /// this agent's ([`super::dynamic_chunks_claimed`] counts the process's);
    /// the chunk space is how many chunks its Region can hold.
    pub(in super::super) fn dynamic_row_usage(&self) -> (u32, u32, u64, u32, u32) {
        let chunks = (self.chunks.inline().len() + self.chunks.more.len()) as u32;
        let fresh = if chunks == 0 {
            0
        } else {
            chunks * DYNAMIC_CHUNK_ROWS - (self.chunk_end - self.next_row)
        };
        let space =
            (self.row_limit() as u32).saturating_sub(DYNAMIC_BASE_ROWS) / DYNAMIC_CHUNK_ROWS;
        (
            fresh,
            self.free_rows.len() as u32,
            self.minted,
            chunks,
            space,
        )
    }

    /// Publish `record` under `identity` at a dynamic row: the row this slab
    /// freed last, at its next generation, or else the next fresh row of its
    /// current chunk (claiming a chunk when the last is spent). Taking a
    /// freed row first keeps the rows a bounded set of live shapes needs
    /// bounded, however many are minted and retired.
    pub(in super::super) fn publish_dynamic(
        &mut self,
        identity: ShapeId,
        record: ShapeRecord,
    ) -> Result<PublishedShape, PublishError> {
        if let Some(&entry) = self.free_rows.last() {
            let (row, generation) = Self::unpack_free(entry);
            let word = Self::word_for(identity, row, generation, &record)?;
            // The free row is no present record's, so `publish` cannot take
            // the existing-identity branch for it: a present identity is a
            // conflict. The entry leaves the list only once it is published.
            let published = self.publish(identity, word, record)?;
            self.free_rows.pop();
            self.minted += 1;
            return Ok(published);
        }
        if self.next_row >= self.chunk_end {
            let start = CHUNKS.claim(self.row_limit())?;
            self.chunks.push(start);
            self.next_row = start;
            self.chunk_end = start + DYNAMIC_CHUNK_ROWS;
        }
        // A present identity always carries a different row than the fresh one
        // chosen here, so `publish` reports it as a conflict.
        let word = Self::word_for(identity, self.next_row, 0, &record)?;
        let published = self.publish(identity, word, record)?;
        self.next_row += 1;
        self.minted += 1;
        self.row_bound = self.row_bound.max(self.next_row);
        if self.agent {
            // The directory buffers were published by `publish` when they
            // moved; only the receivers' row bound grows with every mint.
            agent_shape_dir()[0]
                .flat_ids
                .set(Self::flat_ids_of(self.row_bound));
        }
        Ok(published)
    }

    /// The flat directory starts at row [`FUNCTION_FAMILY_ROWS`]: its base.
    pub(super) fn flat_base_of(rows: *mut ShapeRecord) -> *mut ShapeRecord {
        if rows.is_null() {
            rows
        } else {
            rows.wrapping_add(crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize)
        }
    }

    /// The flat directory's bound: the issued rows above the family rows.
    pub(super) fn flat_ids_of(row_bound: u32) -> usize {
        row_bound.saturating_sub(crate::codegen_abi::FUNCTION_FAMILY_ROWS) as usize
    }

    /// The word of `identity`'s record at `row`, the row's occupant number
    /// `generation`.
    pub(super) fn word_for(
        identity: ShapeId,
        row: u32,
        generation: u32,
        record: &ShapeRecord,
    ) -> Result<LayoutWord, PublishError> {
        let (band, _) = locate(identity.0);
        if band >= 3 || !super::super::shape_id_kind_admits(identity.0, record.proto_id) {
            return Err(PublishError::InvalidWord);
        }
        // The function family records keep their identities in the exotic
        // identity band; their closure header words are the dictionary band,
        // kind 3, physical rows 0..9: the top row bits, the last words below
        // the exotic band (see `FUNCTION_LAYOUT_WORD`).
        let family = identity
            .0
            .wrapping_sub(crate::codegen_abi::FUNCTION_SHAPE_BASE)
            < crate::codegen_abi::FUNCTION_FAMILY_ROWS;
        let (band, kind) = if family {
            (
                crate::codegen_abi::LAYOUT_BAND_DICTIONARY,
                crate::codegen_abi::LAYOUT_KIND_MIXED,
            )
        } else {
            (band as u32, super::super::proto_id_kind(record.proto_id))
        };
        WordSplit::<GB>::encode(LayoutRow(row), generation, band, kind)
            .ok_or(PublishError::Capacity)
    }

    #[inline(always)]
    pub(super) fn publish(
        &mut self,
        identity: ShapeId,
        word: LayoutWord,
        record: ShapeRecord,
    ) -> Result<PublishedShape, PublishError> {
        if let Some(p) = self.record_ptr(identity) {
            let existing = unsafe { &*p };
            let agrees = existing.layout_word == word
                && existing.integrity_flags() == record.integrity_flags()
                && existing.facts_match_proto_with_special(
                    // An empty key list is the same fact whether the request
                    // carries no keys array (a deferred-width class birth) or
                    // the canonical empty one: one identity may be requested
                    // from both.
                    if record.logical_key_count == 0 && existing.logical_key_count == 0 {
                        existing.keys
                    } else {
                        record.keys
                    },
                    LayoutFacts {
                        logical_key_count: record.logical_key_count,
                        live_inline_slot_count: record.live_inline_slot_count,
                        semantic_generation: record.semantic_generation,
                        object_kind: record.object_kind(),
                        hole_count: record.hole_count,
                        proto_id: record.proto_id,
                    },
                    LaneFacts {
                        summary: record.summary(),
                        rep: record.rep,
                        infos: record.constfn_infos(),
                        brands: record.brands(),
                    },
                );
            unsafe {
                record.release_extras();
            }
            return if agrees {
                Ok(PublishedShape { identity, word })
            } else {
                Err(PublishError::IdentityConflict)
            };
        }
        let row = Self::row_of(word) as usize;
        let ptr = self.region.prepare(row)?;
        if unsafe { (*ptr).present() } {
            return Err(PublishError::RowConflict);
        }
        self.write_record(ptr, identity.0, word, record);
        self.place(row, identity, ptr);
        Ok(PublishedShape { identity, word })
    }

    /// Enter the record just written at `row` (`ptr`) under `identity`: the
    /// region's commit view and the id directory.
    #[inline(always)]
    fn place(&mut self, row: usize, identity: ShapeId, ptr: *mut ShapeRecord) {
        // Leaves are boxed in place: the commit view moves only with the top
        // vector.
        if self.region.published(row) {
            self.publish_commit();
        }
        let (band, index) = locate(identity.0);
        let (page, chunk, slot) = Self::split(index);
        let dir = self.dir_mut(band as u8);
        let resized = page >= dir.len();
        if resized {
            dir.resize_with(page + 1, Slot::empty);
        }
        *dir[page].owned_or_alloc()[chunk].owned_or_alloc()[slot].get_mut() = ptr;
        self.len += 1;
        if resized {
            self.publish_dir();
        }
    }

    /// Requires a live carrier; bounds alone do not authorize a Region read.
    pub(in super::super) unsafe fn record_for_handle(&self, word: LayoutWord) -> *mut ShapeRecord {
        self.region.base().add(Self::row_of(word) as usize)
    }

    #[cfg(test)]
    pub(in super::super) fn handle_by_identity(&self, identity: ShapeId) -> Option<LayoutWord> {
        self.record_ptr(identity)
            .map(|p| unsafe { (*p).layout_word })
    }

    /// Is `word` a row of the static prefix (an image or intrinsic layout
    /// that generated code names as an immediate)?
    pub(in super::super) fn row_is_static(&self, word: LayoutWord) -> bool {
        Self::row_of(word) < self.static_rows
    }

    /// Clear the record under `id`, returning it if it was present.
    pub(in super::super) fn remove(&mut self, id: ShapeId) -> Option<ShapeRecord> {
        let (band, index) = locate(id.0);
        if band >= 3 {
            return None;
        }
        let (page, chunk, slot) = Self::split(index);
        let link = self.dir_mut(band as u8).get_mut(page)?.owned_mut()?[chunk].owned_mut()?[slot]
            .get_mut();
        let p = std::ptr::NonNull::new(*link)?.as_ptr();
        // Membership disappears before the Region can be discarded.
        *link = std::ptr::null_mut();
        let mut previous = unsafe { *p };
        crate::object::layout_probe::release_probe(previous.probe);
        previous.probe = 0;
        unsafe {
            *p = ShapeRecord::EMPTY;
        }
        self.len -= 1;
        self.region
            .retired(Self::row_of(previous.layout_word) as usize);
        self.recycle_row(previous.layout_word);
        Some(previous)
    }

    /// The physical row of `word`, its generation dropped.
    #[inline(always)]
    pub(super) fn row_of(word: LayoutWord) -> u32 {
        WordSplit::<GB>::row(word).0
    }

    /// Rows this slab may name: its Region's, and the row space a word of
    /// this split can encode.
    fn row_limit(&self) -> usize {
        self.region
            .capacity()
            .min(WordSplit::<GB>::ROW_CAPACITY as usize)
    }

    fn pack_free(row: u32, generation: u32) -> u32 {
        generation << WordSplit::<GB>::ROW_BITS | row
    }

    fn unpack_free(entry: u32) -> (u32, u32) {
        (
            entry & WordSplit::<GB>::ROW_BITS_MASK,
            entry >> WordSplit::<GB>::ROW_BITS,
        )
    }

    /// The row of the record `word` named is empty and unreferenced: offer it
    /// to the next publication at its next generation, so a word still held
    /// for its last occupant no longer names the new one. Not a static row
    /// (generated code names those, and the function family words, as
    /// immediates) and not a row with no generation left to give: those are
    /// retired for good.
    fn recycle_row(&mut self, word: LayoutWord) {
        let row = Self::row_of(word);
        if row < DYNAMIC_BASE_ROWS {
            return;
        }
        if let Some(generation) = WordSplit::<GB>::next_generation(word) {
            self.free_rows.push(Self::pack_free(row, generation));
        }
    }

    /// Whether the record at `p` is the occupant `word` was minted for. A
    /// word whose row was retired and reused names the new occupant's row,
    /// but not its generation. Without generation bits there is no reuse and
    /// nothing to tell apart.
    ///
    /// # Safety
    /// `p` is a record cell of a Region.
    #[inline(always)]
    unsafe fn occupant_is(p: *const ShapeRecord, word: LayoutWord) -> bool {
        GB == 0 || WordSplit::<GB>::same_generation((*p).layout_word, word)
    }

    /// Visit every present record in id order. The callback may write
    /// through the record pointer; it must not insert or remove.
    pub(in super::super) fn for_each(&self, mut f: impl FnMut(ShapeId, *mut ShapeRecord)) {
        for dict in [0u8, 1, 2] {
            for (page_index, page) in self.dir(dict).iter().enumerate() {
                let Some(page) = page.owned() else {
                    continue;
                };
                for (chunk_index, chunk) in page.iter().enumerate() {
                    let Some(chunk) = chunk.owned() else {
                        continue;
                    };
                    let base = ((page_index << PAGE_SHIFT) | chunk_index) << CHUNK_SHIFT;
                    for (slot, cell) in chunk.iter().enumerate() {
                        let p = unsafe { *cell.get() };
                        if !p.is_null() {
                            f(ShapeId(Self::id_of(dict, base | slot)), p);
                        }
                    }
                }
            }
        }
    }

    /// Every present id, in id order.
    #[cfg(test)]
    pub(in super::super) fn ids(&self) -> Vec<ShapeId> {
        let mut ids = Vec::with_capacity(self.len);
        self.for_each(|id, _| ids.push(id));
        ids
    }

    /// Free chunks that hold no present record, and pages that hold no
    /// chunk. Called once per major collection, after dead-key pruning:
    /// retirement is monotonic in id order for the common workload, so the
    /// oldest chunks empty first.
    pub(in super::super) fn release_empty_chunks(&mut self) {
        for band in 0..3 {
            let dir = self.dir_mut(band);
            for page in dir.iter_mut() {
                if let Some(chunks) = page.owned_mut() {
                    for chunk in chunks.iter_mut() {
                        if chunk
                            .owned()
                            .is_some_and(|c| c.iter().all(|p| unsafe { (*p.get()).is_null() }))
                        {
                            chunk.release();
                        }
                    }
                    if chunks.iter().all(|c| c.is_shared()) {
                        page.release();
                    }
                }
            }
            while dir.last().is_some_and(|p| p.is_shared()) {
                dir.pop();
            }
            dir.shrink_to_fit();
        }
        self.publish_dir();
    }

    /// Publish every band's page vector into [`AGENT_SHAPE_DIR_TLS`], if this is
    /// the agent's slab. Called after every change to a page vector (a
    /// resize or shrink moves its buffer); a page or chunk allocated or
    /// released in place is visible through the published buffer already.
    #[inline]
    pub(super) fn publish_commit(&self) {
        if self.agent {
            let (tops, len, shift) = self.region.commit_view();
            agent_commit().0.set(tops);
            agent_commit().1.set(len);
            agent_commit().2.set(shift);
        }
    }

    pub(super) fn publish_dir(&self) {
        if !self.agent {
            return;
        }
        self.publish_commit();
        for (band, dir) in [&self.pages, &self.dict_pages, &self.exotic_pages]
            .into_iter()
            .enumerate()
        {
            agent_shape_dir()[band].pages.set(dir.as_ptr());
            agent_shape_dir()[band].len.set(dir.len());
        }
        agent_shape_dir()[0]
            .flat_base
            .set(Self::flat_base_of(self.region.base()));
        agent_shape_dir()[0]
            .flat_ids
            .set(Self::flat_ids_of(self.row_bound));
        agent_shape_dir()[0]
            .proto_cell
            .set(crate::array::object_prototype_cell());
        agent_shape_dir()[0]
            .word_dir
            .set(super::super::shapes_prototype::agent_word_dir_addr());
        // Emitted read sites hand the ordinary entry's address to the miss
        // front from the agent's pointer block; publish it with the directory.
        crate::agent_ptrs::publish(
            crate::agent_ptrs::AGENT_PTR_SHAPE_DIR,
            ShapeSlab::ordinary_dir_addr(),
        );
    }

    /// The checked read of a held word (memo, record link, parameter) in the
    /// directory `dir` and the commit view `commit` of one Region: tag, band,
    /// row below the issued bound, record present (and, where the
    /// reservation is not readable, row committed), and the record's
    /// occupant the word's generation. This agent's are `AGENT_SHAPE_DIR_TLS[0]`
    /// and `AGENT_COMMIT_TLS`. `FAMILY` also answers the function family words.
    #[inline(always)]
    pub(super) fn record_for_word_in<const FAMILY: bool>(
        dir: &BandDir,
        commit: &CommitView,
        word: LayoutWord,
    ) -> Option<*mut ShapeRecord> {
        if word.0 & crate::codegen_abi::LAYOUT_TAG == 0 {
            return None;
        }
        let base = dir.flat_base.get();
        if base.is_null() {
            return ShapeSlab::unpublished_record_for_word(word.0);
        }
        if word.band() >= 3 {
            return None;
        }
        // Row bits = directory index (physical row - LAYOUT_ROW_BIAS) below
        // the bound; only the function family words (top row bits) name a
        // physical row below `flat_base`, read out of line.
        let idx = WordSplit::<GB>::row_bits(word) as usize;
        if idx >= dir.flat_ids.get() {
            return if FAMILY {
                Self::family_record_for_word_in(dir, commit, word)
            } else {
                None
            };
        }
        if !flat::RESERVATION_READABLE
            && !unsafe {
                flat::committed_in(
                    commit.0.get(),
                    commit.1.get(),
                    commit.2.get(),
                    idx + crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize,
                )
            }
        {
            return None;
        }
        // SAFETY: an issued row of the published directory.
        let p = unsafe { base.add(idx) };
        (unsafe { (*p).present() && Self::occupant_is(p, word) }).then_some(p)
    }

    /// [`Self::record_for_word_in`] for a word whose row bits are at or above
    /// the directory bound: present only for a function family word
    /// (physical rows `0..FUNCTION_FAMILY_ROWS`, below `flat_base`).
    #[inline(never)]
    fn family_record_for_word_in(
        dir: &BandDir,
        commit: &CommitView,
        w: LayoutWord,
    ) -> Option<*mut ShapeRecord> {
        let family = crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize;
        let row = Self::row_of(w) as usize;
        if row >= family
            || !flat::RESERVATION_READABLE
                && !unsafe {
                    flat::committed_in(commit.0.get(), commit.1.get(), commit.2.get(), row)
                }
        {
            return None;
        }
        let p = dir.flat_base.get().wrapping_sub(family).wrapping_add(row);
        (unsafe { (*p).present() && Self::occupant_is(p, w) }).then_some(p)
    }

    /// Requires an existing owner/carrier; never use for identity absence checks.
    pub(in super::super) fn handle_record_ptr(&self, word: LayoutWord) -> Option<*mut ShapeRecord> {
        let row = Self::row_of(word);
        if word.0 & crate::codegen_abi::LAYOUT_TAG == 0
            || word.band() >= 3
            || row >= self.row_bound
            || !flat::RESERVATION_READABLE && !self.region.row_committed(row as usize)
        {
            return None;
        }
        let p = unsafe { self.record_for_handle(word) };
        (unsafe { (*p).present() && Self::occupant_is(p, word) }).then_some(p)
    }
    #[cfg(test)]
    pub(in super::super) fn region_row_committed(&self, row: usize) -> bool {
        self.region.row_committed(row)
    }
    #[cfg(test)]
    pub(in super::super) fn region_rows_per_page(&self) -> usize {
        self.region.page / core::mem::size_of::<ShapeRecord>()
    }
    pub(in super::super) fn get_handle(&self, word: LayoutWord) -> Option<ShapeRecord> {
        self.handle_record_ptr(word).map(|p| unsafe { *p })
    }
    pub(in super::super) fn lift_handle(&self, word: LayoutWord) -> Option<ShapeDescriptor> {
        self.handle_record_ptr(word)
            .map(|p| unsafe { (*p).lift(p) })
    }
    pub(in super::super) fn remove_handle(&mut self, word: LayoutWord) -> Option<ShapeRecord> {
        let p = self.handle_record_ptr(word)?;
        self.remove(unsafe { (*p).shape_id })
    }
    pub(in super::super) fn for_each_handle(
        &self,
        mut f: impl FnMut(LayoutWord, *mut ShapeRecord),
    ) {
        self.for_each(|_, p| f(unsafe { (*p).layout_word }, p));
    }

    /// Every present record is the only holder of its extension. A heap box
    /// two records hold is freed twice; an image header two records hold is
    /// cleared under the survivor by the first retirement
    /// (`ShapeRecord::release_extras`), and a lost `to_any` bit is a wrong
    /// ConstFn proof. No allocator sees the second case. `Ok`: the records
    /// with an extension, and those of them in the program image. `Err`: two
    /// records of one extension. The scan's list dies with the call.
    #[cold]
    #[inline(never)]
    pub(in super::super) fn extras_owners(&self) -> Result<(u32, u32), [LayoutWord; 2]> {
        let mut held: Vec<(usize, LayoutWord)> = Vec::new();
        let mut image = 0;
        self.for_each(|_, record| {
            // SAFETY: live slab record, read immediately.
            let record = unsafe { &*record };
            if record.has_boxed_extras() {
                // By the address, so a holder that lost the tag is seen too.
                held.push((record.extras_ptr() as usize, record.layout_word));
                image += u32::from(record.extras & IMAGE_EXTRAS != 0);
            }
        });
        held.sort_unstable_by_key(|&(extras, word)| (extras, word.0));
        match held.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            Some(pair) => Err([pair[0].1, pair[1].1]),
            None => Ok((held.len() as u32, image)),
        }
    }

    #[cfg(test)]
    pub(in super::super) fn clear(&mut self) {
        let ids = self.ids();
        for id in ids {
            if let Some(r) = self.remove(id) {
                unsafe {
                    r.release_extras();
                }
            }
        }
        for band in 0..3 {
            Self::free_dir(self.dir_mut(band), band);
        }
        // Every row the removals freed is offered again at its next
        // generation, as after any other retirement.
        self.publish_dir();
        self.protos.reset();
    }

    /// Bytes held: the page directory, every allocated page and every
    /// allocated chunk.
    pub(in super::super) fn estimated_bytes(&self) -> usize {
        let mut pages = 0usize;
        let mut chunks = 0usize;
        for page in self
            .pages
            .iter()
            .chain(self.dict_pages.iter())
            .chain(self.exotic_pages.iter())
            .filter_map(Slot::owned)
        {
            pages += 1;
            chunks += page.iter().filter(|c| !c.is_shared()).count();
        }
        (self.pages.capacity() + self.dict_pages.capacity() + self.exotic_pages.capacity())
            * std::mem::size_of::<Page>()
            + pages * PAGE_LEN * std::mem::size_of::<Slot<ChunkCells>>()
            + chunks * CHUNK_LEN * std::mem::size_of::<*mut ShapeRecord>()
            + self.region.committed_bytes()
    }

    /// The record Region's held OS pages.
    pub(in super::super) fn region_pages(&self) -> usize {
        self.region.committed_bytes() / self.region.page
    }

    /// Allocated chunks (diagnostics).
    #[cfg(test)]
    pub(in super::super) fn chunk_count(&self) -> usize {
        self.pages
            .iter()
            .chain(self.dict_pages.iter())
            .chain(self.exotic_pages.iter())
            .filter_map(Slot::owned)
            .map(|page| page.iter().filter(|c| !c.is_shared()).count())
            .sum()
    }

    /// Free every page and chunk a directory owns, and empty it.
    pub(super) fn free_dir(dir: &mut Vec<Page>, _band: u8) {
        for page in dir.iter_mut() {
            if let Some(chunks) = page.owned_mut() {
                for chunk in chunks.iter_mut() {
                    chunk.release();
                }
            }
            page.release();
        }
        dir.clear();
    }
}

impl ShapeSlab {
    /// The address of THIS thread's ordinary-band directory
    /// (`AGENT_SHAPE_DIR_TLS[0]`), as an opaque pointer for
    /// [`Self::ordinary_record_in`]. Stable for the thread's life (a
    /// const-initialised `#[thread_local]` with no destructor), so the agent
    /// publishes it into its `PERRY_AGENT_PTRS` slot and emitted code hands it
    /// to the megamorphic read confirm, which then reads no thread-local at
    /// all (a runtime thread-local access is a `__tls_get_addr` call on ELF
    /// and a TLV thunk call on Darwin, which would give the stub a frame).
    #[inline]
    pub(crate) fn ordinary_dir_addr() -> *const u8 {
        &agent_shape_dir()[0] as *const BandDir as *const u8
    }

    /// The agent's atom index lives at `table` from now on.
    ///
    /// Never inlined: a copy of this body in another codegen unit (its caller
    /// is `string::intern`) names `AGENT_SHAPE_DIR_TLS` from outside the unit
    /// that defines it, which exports the thread-local and turns every access
    /// to it from local-dynamic into general-dynamic TLS (one more
    /// instruction at each directory read of the whole runtime).
    #[inline(never)]
    pub(crate) fn publish_agent_atoms(table: *const u8) {
        agent_shape_dir()[0].atoms.set(table);
    }

    /// `table` is being dropped: the directory names it no longer.
    #[inline(never)]
    pub(crate) fn retract_agent_atoms(table: *const u8) {
        if agent_shape_dir()[0].atoms.get() == table {
            agent_shape_dir()[0].atoms.set(std::ptr::null());
        }
    }

    /// The record of ShapeId `id` in the ordinary directory at `dir` (this
    /// thread's [`Self::ordinary_dir_addr`], or `PERRY_EMPTY_SHAPE_DIR`), or
    /// `None` past its pages: the ordinary band of [`Self::agent_record`], for
    /// the megamorphic read, with no band select and no thread-local access.
    /// Any other id (dictionary, exotic, not a ShapeId) indexes past the
    /// ordinary directory, whose pages stop below the dictionary band. Inside
    /// the pages the record may be absent (the shared `ShapeRecord::EMPTY`):
    /// its position bound is 0, the confirm's answer for it anyway.
    ///
    /// The page bound is a branch here, not [`Self::walk`]'s select: the
    /// megamorphic read's ids are the receivers' own, all inside the pages,
    /// so the branch is predicted and costs less than the select's address
    /// arithmetic (lead_mega1: 138.4 instructions/read with it, 139.9 with the
    /// select).
    ///
    /// # Safety
    /// `dir` is this thread's [`Self::ordinary_dir_addr`] or
    /// `PERRY_EMPTY_SHAPE_DIR`; never null.
    #[inline(always)]
    pub(in super::super) unsafe fn ordinary_record_in<'a>(
        dir: *const u8,
        word: LayoutWord,
    ) -> Option<&'a ShapeRecord> {
        let dir = &*(dir as *const BandDir);
        let rel = LayoutWord(word.0).flat_index(dir.flat_ids.get())?;
        Some(&*dir.flat_base.get().add(rel))
    }

    /// [`Self::ordinary_record_in`] for a HELD word (a memo, not a receiver's
    /// header): the row's occupant must also be the one `word` was minted
    /// for. Without generation bits (every 64-bit target) the extra test is
    /// constant and the read is the same code.
    ///
    /// # Safety
    /// As [`Self::ordinary_record_in`].
    #[inline(always)]
    pub(in super::super) unsafe fn ordinary_record_checked_in<'a>(
        dir: *const u8,
        word: LayoutWord,
    ) -> Option<&'a ShapeRecord> {
        let record = Self::ordinary_record_in(dir, word)?;
        Self::occupant_is(record, word).then_some(record)
    }

    /// The record `id` names in THIS agent's slab — never null. An id that
    /// names no record here (never minted, retired, not a ShapeId at all, or
    /// read before the agent built its runtime state) reads the shared
    /// `ShapeRecord::EMPTY`: not present, position bound 0, every lane `Any`.
    /// A caller whose answer for "no record" is exactly that reads the fields
    /// with no presence test; any other caller tests `present()`.
    ///
    /// The whole lookup: one thread-local load of the band's directory, the
    /// band select, and two dependent loads (page, chunk). No `state()`.
    ///
    /// The pointer must not be written unless the record is present (the
    /// shared empty is never written), and stays valid until the record is
    /// removed.
    #[inline(always)]
    pub(in super::super) fn agent_record(id: ShapeId) -> *mut ShapeRecord {
        let rel = id.0.wrapping_sub(SHAPE_ID_BASE);
        let band = band_of(rel);
        let dir = &agent_shape_dir()[band];
        let index = rel.wrapping_sub(dir.base_rel) as usize;
        let ptr = unsafe { Self::walk(dir.pages.get(), dir.len.get(), index) };
        if ptr.is_null() {
            std::ptr::addr_of!(EMPTY_RECORD.0).cast_mut()
        } else {
            ptr
        }
    }

    /// The record of a held word (memo, record link, parameter): checked
    /// against this agent's issued rows, so a retired, unpublished or
    /// other-agent word answers absent: its row reads the zero (absent)
    /// record of a readable reservation, or on Windows, where a reservation
    /// cannot be read, the page bookkeeping answers first.
    pub(in super::super) fn agent_record_for_word(word: LayoutWord) -> *mut ShapeRecord {
        Self::agent_record_for_word_present(word)
            .unwrap_or(std::ptr::addr_of!(EMPTY_RECORD.0).cast_mut())
    }
    #[inline(always)]
    pub(in super::super) fn agent_record_for_word_present(
        word: LayoutWord,
    ) -> Option<*mut ShapeRecord> {
        Self::agent_record_for_word_in::<true>(word)
    }

    /// [`Self::agent_record_for_word_present`] for a word that is no function
    /// family word (a runtime layout word: its row bits are below
    /// `RUNTIME_LAYOUT_ROWS - LAYOUT_ROW_BIAS`): only the flat rows can hold
    /// its record, so row bits at or above the directory bound answer absent.
    #[inline(always)]
    pub(in super::super) fn agent_record_for_flat_word_present(
        word: LayoutWord,
    ) -> Option<*mut ShapeRecord> {
        Self::agent_record_for_word_in::<false>(word)
    }

    /// The checked record read of this thread's directory; `FAMILY` also
    /// answers the function family words (row bits at or above the bound,
    /// physical rows below `flat_base`).
    #[inline]
    fn agent_record_for_word_in<const FAMILY: bool>(word: LayoutWord) -> Option<*mut ShapeRecord> {
        Self::record_for_word_in::<FAMILY>(&agent_shape_dir()[0], agent_commit(), word)
    }

    /// A slab that publishes nothing (tests): the slab answers.
    #[cold]
    #[inline(never)]
    pub(super) fn unpublished_record_for_word(word: u32) -> Option<*mut ShapeRecord> {
        // The object part of a wasm program creates the state at start-up, so
        // without a state there is no record.
        #[cfg(target_family = "wasm")]
        let state = crate::state::existing()?;
        #[cfg(not(target_family = "wasm"))]
        let state = crate::state::state();
        state.shapes.slab().handle_record_ptr(LayoutWord(word))
    }

    /// A live receiver's own header word, or zero for an unshaped receiver.
    /// The receiver is the carrier, so the unchecked read is sound; never use
    /// this for a word read from a memo, a record or a parameter.
    #[inline(always)]
    pub(in super::super) fn agent_record_for_receiver(word: u32) -> *mut ShapeRecord {
        Self::receiver_row_record(word).unwrap_or(std::ptr::addr_of!(EMPTY_RECORD.0).cast_mut())
    }
    #[inline(always)]
    pub(in super::super) fn agent_record_for_receiver_present(
        word: u32,
    ) -> Option<*mut ShapeRecord> {
        let p = Self::receiver_row_record(word)?;
        unsafe { (*p).present() }.then_some(p)
    }
    /// The row cell a receiver word names, if it is an issued row. A layout
    /// word is tagged and in band 0..=2. With the tag flipped and the shadow
    /// and kind bits cleared, a band-0 word is its row, and rows are below
    /// `1 << LAYOUT_BAND_SHIFT`: so an ordinary receiver (the common one) is a
    /// single compare against the row bound, and an untagged word reads as at
    /// least `LAYOUT_TAG` and fails it. Bands 1 and 2 (dictionary, exotic)
    /// take the second test; band 3 is no layout word and fails it.
    #[inline(always)]
    pub(super) fn receiver_row_record(word: u32) -> Option<*mut ShapeRecord> {
        use crate::codegen_abi::{
            LAYOUT_GEN_MASK, LAYOUT_KIND_MASK, LAYOUT_SHADOW_BIT, LAYOUT_TAG,
        };
        let dir = &agent_shape_dir()[0];
        let bound = dir.flat_ids.get();
        // The flat directory starts at physical row LAYOUT_ROW_BIAS: a band-0
        // word's row bits are its index there; the other bands (the family
        // words among them) take the out-of-line read. The generation is no
        // part of the index, and is not checked: the receiver is the carrier,
        // and retirement never drops a record a live receiver carries.
        let rel = (word & !(LAYOUT_SHADOW_BIT | LAYOUT_KIND_MASK | LAYOUT_GEN_MASK))
            .wrapping_sub(LAYOUT_TAG) as usize;
        if rel >= bound {
            return Self::receiver_row_record_banded(word, bound);
        }
        // SAFETY: an issued row of this agent's readable reservation.
        Some(unsafe { dir.flat_base.get().add(rel) })
    }
    /// [`Self::receiver_row_record`] for a word outside band 0 (dictionary,
    /// exotic) or no issued row: out of line, so the inlined ordinary read
    /// stays one compare.
    #[cold]
    #[inline(never)]
    pub(super) fn receiver_row_record_banded(word: u32, bound: usize) -> Option<*mut ShapeRecord> {
        Self::row_record_any_band(word, bound)
    }
    /// A live closure's own word, read in line: function words name family
    /// rows (below `flat_base`) or other bands, so the band-0 compare of
    /// [`Self::receiver_row_record`] would always miss for them.
    #[inline(always)]
    pub(in super::super) fn agent_record_for_function_receiver_present(
        word: u32,
    ) -> Option<*mut ShapeRecord> {
        let p = Self::row_record_any_band(word, agent_shape_dir()[0].flat_ids.get())?;
        unsafe { (*p).present() }.then_some(p)
    }
    /// [`Self::agent_record_for_function_receiver_present`] through the
    /// directory a compiled site passed, so the caller names no thread-local
    /// (a leaf). A directory with no issued row (`PERRY_EMPTY_SHAPE_DIR`
    /// before the agent exists) has no family rows either.
    ///
    /// # Safety
    /// `dir` is this agent's ordinary directory or `PERRY_EMPTY_SHAPE_DIR`.
    #[inline(always)]
    pub(in super::super) unsafe fn function_receiver_record_in(
        dir: *const u8,
        word: u32,
    ) -> Option<*mut ShapeRecord> {
        let dir = unsafe { &*(dir as *const BandDir) };
        let bound = dir.flat_ids.get();
        if bound == 0 {
            return None;
        }
        let p = Self::row_record_any_band_in(dir, word, bound)?;
        unsafe { (*p).present() }.then_some(p)
    }
    /// The row cell of a word in any band 0..=2, or `None`.
    #[inline(always)]
    fn row_record_any_band(word: u32, bound: usize) -> Option<*mut ShapeRecord> {
        Self::row_record_any_band_in(&agent_shape_dir()[0], word, bound)
    }
    /// [`Self::row_record_any_band`] in the band directory `dir`.
    #[inline(always)]
    fn row_record_any_band_in(dir: &BandDir, word: u32, bound: usize) -> Option<*mut ShapeRecord> {
        use crate::codegen_abi::{
            LAYOUT_BAND_SHIFT, LAYOUT_ROW_BITS_MASK, LAYOUT_SHADOW_BIT, LAYOUT_TAG,
        };
        let w = word & !LAYOUT_SHADOW_BIT;
        if w.wrapping_sub(LAYOUT_TAG) >= 3 << LAYOUT_BAND_SHIFT {
            return None;
        }
        let row =
            (w.wrapping_add(crate::codegen_abi::LAYOUT_ROW_BIAS) & LAYOUT_ROW_BITS_MASK) as usize;
        let family = crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize;
        if row >= bound + family {
            return None;
        }
        // `flat_base` is row FUNCTION_FAMILY_ROWS; this read names every row.
        Some(dir.flat_base.get().wrapping_sub(family).wrapping_add(row))
    }

    /// [`Self::agent_record`], or `None` when the record is absent.
    #[inline(always)]
    pub(in super::super) fn agent_record_present(id: ShapeId) -> Option<*mut ShapeRecord> {
        let record = Self::agent_record(id);
        // SAFETY: `agent_record` never returns null or a dead cell.
        unsafe { (*record).present() }.then_some(record)
    }
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
impl ShapeSlab {
    pub(in super::super) fn snap22_counts(&self) -> (usize, u32, u32, usize) {
        (
            self.len,
            self.next_row,
            self.chunk_end,
            self.region.capacity(),
        )
    }
}

/// The facts of `record`'s key list: the image's, when the list is a node the
/// program's seed image proved plain (`SEED_KEYS_PLAIN`) and the record has no
/// attribute summary, else read key by key ([`ListFacts::of`]). With
/// `PERRY_SEED_IMAGE_VERIFY` compiled in, an image answer is checked against
/// the read one.
///
/// # Safety
/// `record.keys` is 0 or a live keys array of the record.
#[inline]
unsafe fn list_facts_for(record: &ShapeRecord) -> ListFacts {
    if record.keys != 0
        && record.logical_key_count != 0
        && record.summary() == 0
        && crate::object::canonical_keys::node_keys_are_plain(record.keys_node(), record.keys)
    {
        if crate::object::canonical_keys::seed_image_verifies() {
            verify_plain_list(record);
        }
        return ListFacts::PLAIN;
    }
    ListFacts::of(record)
}

#[cold]
#[inline(never)]
unsafe fn verify_plain_list(record: &ShapeRecord) {
    let read = ListFacts::of(record);
    if read != ListFacts::PLAIN {
        // Through `raw_stderr`, not `eprintln!`: the first touch of the shape
        // table runs this under GC-leaf helpers (`init_state` from a probe).
        let mut line = crate::raw_stderr::Line::new();
        line.str("Perry internal error: the seed image's plain key facts differ from the list's: ");
        read.report(&mut line);
        line.str(" (keys ")
            .hex(record.keys)
            .str(", ")
            .dec(u64::from(record.logical_key_count))
            .str(" keys)")
            .emit();
        std::process::abort();
    }
    crate::object::canonical_keys::note_plain_list_verified();
}

#[cfg(test)]
thread_local! {
    /// Records `ShapeSlab::written` derived on this thread (R-STATIC-BAND S4.4
    /// tests: a copied row derives none).
    static WRITTEN_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The records `ShapeSlab::written` derived on this thread so far.
#[cfg(test)]
pub(crate) fn written_calls() -> u32 {
    WRITTEN_CALLS.with(|calls| calls.get())
}
