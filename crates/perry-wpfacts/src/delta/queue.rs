//! Paged storage for live deliveries. Node headers link only their pending events.
use super::{Batch, Delta, Event, Values};
const PAGE: usize = (4096 - 2 * std::mem::size_of::<u32>()) / std::mem::size_of::<Slot>();
#[derive(Clone, Debug, Default)]
pub struct Pending {
    // A circular FIFO: the tail links back to the first event.
    tail: u32,
}
#[derive(Clone, Debug)]
struct Slot {
    event: Option<Event>,
    next: u32,
    // Only the tail counts the entire queue. Each pending token is new to
    // this node, so the count fits the token ID space even across batches.
    len: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Slot>() == 40);
#[derive(Clone, Debug)]
struct Page {
    slots: [Slot; PAGE],
    free: u32,
    live: u32,
}
impl Page {
    fn new() -> Self {
        Self {
            slots: std::array::from_fn(|i| Slot {
                event: None,
                len: 0,
                next: if i + 1 == PAGE { 0 } else { i as u32 + 2 },
            }),
            free: 1,
            live: 0,
        }
    }
}
#[derive(Clone, Debug, Default)]
struct PageEntry {
    page: Option<Box<Page>>,
    prev: u32,
    next: u32,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct EventQueue {
    pages: Vec<PageEntry>,
    available: u32,
    free_page: u32,
    live: usize,
}
impl EventQueue {
    fn slot(&self, id: u32) -> &Slot {
        let i = id as usize - 1;
        &self.pages[i / PAGE].page.as_ref().unwrap().slots[i % PAGE]
    }
    fn slot_mut(&mut self, id: u32) -> &mut Slot {
        let i = id as usize - 1;
        &mut self.pages[i / PAGE].page.as_mut().unwrap().slots[i % PAGE]
    }
    fn unlink(&mut self, id: u32) {
        let e = &self.pages[id as usize - 1];
        let (prev, next) = (e.prev, e.next);
        if prev == 0 {
            self.available = next;
        } else {
            self.pages[prev as usize - 1].next = next;
        }
        if next != 0 {
            self.pages[next as usize - 1].prev = prev;
        }
        let e = &mut self.pages[id as usize - 1];
        e.prev = 0;
        e.next = 0;
    }
    fn available(&mut self, id: u32) {
        let next = self.available;
        self.pages[id as usize - 1].next = next;
        if next != 0 {
            self.pages[next as usize - 1].prev = id;
        }
        self.available = id;
    }
    fn allocate(&mut self, event: Event, len: u32) -> u32 {
        if self.available == 0 {
            let id = if self.free_page != 0 {
                let id = self.free_page;
                self.free_page = self.pages[id as usize - 1].next;
                self.pages[id as usize - 1] = PageEntry::default();
                id
            } else {
                assert!(self.pages.len() < (u32::MAX as usize / PAGE));
                self.pages.push(PageEntry::default());
                self.pages.len() as u32
            };
            self.pages[id as usize - 1].page = Some(Box::new(Page::new()));
            self.available(id);
        }
        let id = self.available;
        let page = self.pages[id as usize - 1].page.as_mut().unwrap();
        let offset = page.free - 1;
        let slot = &mut page.slots[offset as usize];
        page.free = slot.next;
        slot.len = len;
        slot.event = Some(event);
        page.live += 1;
        if page.free == 0 {
            self.unlink(id);
        }
        self.live += 1;
        (id - 1) * PAGE as u32 + offset + 1
    }
    fn release(&mut self, id: u32) -> (Event, u32) {
        let i = id as usize - 1;
        let page_id = (i / PAGE + 1) as u32;
        let page = self.pages[i / PAGE].page.as_mut().unwrap();
        let full = page.free == 0;
        let slot = &mut page.slots[i % PAGE];
        let event = slot.event.take().unwrap();
        let next = slot.next;
        slot.next = page.free;
        page.free = (i % PAGE + 1) as u32;
        page.live -= 1;
        let empty = page.live == 0;
        if full {
            self.available(page_id);
        }
        if empty {
            self.unlink(page_id);
            let e = &mut self.pages[i / PAGE];
            e.page = None;
            e.next = self.free_page;
            self.free_page = page_id;
        }
        self.live -= 1;
        if self.live == 0 {
            self.pages = Vec::new();
            self.available = 0;
            self.free_page = 0;
        }
        (event, next)
    }
    pub(crate) fn len(&self, pending: &Pending) -> usize {
        if pending.tail == 0 {
            0
        } else {
            self.slot(pending.tail).len as usize
        }
    }

    fn append_event(&mut self, pending: &mut Pending, event: Event) {
        let len = self.len(pending) + event.values.len();
        let id = self.allocate(event, len as u32);
        let head = if pending.tail == 0 {
            id
        } else {
            std::mem::replace(&mut self.slot_mut(pending.tail).next, id)
        };
        self.slot_mut(id).next = head;
        pending.tail = id;
    }

    fn merge_tail(&mut self, pending: &Pending, boundary: u32, extra: u32) -> Option<&mut Values> {
        if pending.tail == 0 {
            return None;
        }
        let tail = self.slot_mut(pending.tail);
        let event = tail.event.as_mut().unwrap();
        if !event.mergeable || event.boundary != boundary {
            return None;
        }
        tail.len += extra;
        Some(&mut event.values)
    }

    pub(crate) fn split_tail(&mut self, pending: &Pending) {
        if pending.tail != 0 {
            let last = self.slot_mut(pending.tail).event.as_mut().unwrap();
            if last.boundary > 16 {
                last.mergeable = false;
            }
        }
    }
    pub(crate) fn push_to(&mut self, pending: &mut Pending, t: u32, boundary: u32) {
        if let Some(values) = self.merge_tail(pending, boundary, 1) {
            values.push(t);
            return;
        }
        self.append_event(
            pending,
            Event {
                values: Values::Owned(vec![t]),
                boundary,
                had_targets: boundary != 0,
                mergeable: true,
            },
        );
    }
    pub(crate) fn append_to(&mut self, pending: &mut Pending, batch: &Batch, boundary: u32) -> u64 {
        if batch.len() == 0 {
            return 0;
        }
        if let Some(values) = self.merge_tail(pending, boundary, batch.len() as u32) {
            return values.append(batch);
        }
        self.append_event(
            pending,
            Event {
                values: Values::Shared(batch.0.clone()),
                boundary,
                had_targets: boundary != 0,
                mergeable: true,
            },
        );
        batch.0.chunks.len().saturating_sub(1) as u64
    }
    pub(crate) fn take(&mut self, pending: &mut Pending, out: &mut Delta) {
        debug_assert!(out.is_empty());
        let tail = std::mem::take(&mut pending.tail);
        if tail == 0 {
            return;
        }
        let slot = self.slot_mut(tail);
        out.len = slot.len as usize;
        let mut id = std::mem::take(&mut slot.next);
        while id != 0 {
            let (event, next) = self.release(id);
            out.events.push(event);
            id = next;
        }
    }
    fn for_each_mut(&mut self, pending: &Pending, mut f: impl FnMut(&mut Event)) {
        if pending.tail == 0 {
            return;
        }
        let mut id = self.slot(pending.tail).next;
        loop {
            let slot = self.slot_mut(id);
            f(slot.event.as_mut().unwrap());
            if id == pending.tail {
                break;
            }
            id = slot.next;
        }
    }

    /// Drops the pending values `keep` refuses (`Delta::retain`); each
    /// event keeps its subscribers. Returns how many were dropped.
    pub(crate) fn retain(&mut self, pending: &mut Pending, keep: impl Fn(u32) -> bool) -> usize {
        if pending.tail == 0 {
            return 0;
        }
        let mut len = 0;
        self.for_each_mut(pending, |event| len += event.retain(&keep));
        let old = std::mem::replace(&mut self.slot_mut(pending.tail).len, len as u32);
        old as usize - len
    }
    pub(crate) fn remap(&mut self, pending: &Pending, keep: &[bool]) {
        if pending.tail == 0 {
            return;
        }
        let mut rank = Vec::with_capacity(keep.len() + 1);
        rank.push(0u32);
        for &kept in keep {
            rank.push(rank.last().unwrap() + u32::from(kept));
        }
        self.for_each_mut(pending, |event| event.remap(&rank));
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        self.pages.capacity() * std::mem::size_of::<PageEntry>()
            + self.pages.iter().filter(|e| e.page.is_some()).count() * std::mem::size_of::<Page>()
    }
    #[cfg(test)]
    pub(crate) fn snapshot(&self, pending: &Pending) -> Delta {
        let mut out = Delta::default();
        if pending.tail == 0 {
            return out;
        }
        out.len = self.len(pending);
        let mut id = self.slot(pending.tail).next;
        loop {
            let slot = self.slot(id);
            out.events.push(slot.event.as_ref().unwrap().clone());
            if id == pending.tail {
                break;
            }
            id = slot.next;
        }
        out
    }
}
