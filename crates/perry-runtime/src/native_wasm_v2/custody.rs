//! PRIVATE runtime counterpart, intended inside perry-runtime, not yet wired.
//! Only temporary active-call root slots; no Store/JS/realm pointers in a
//! permanent registry. Normal RuntimeRootVisitor scans these exact typed words.
use crate::gc::RuntimeRootVisitor;
use std::cell::{Cell, RefCell};
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RootWord {
    pub kind: u32,
    pub reserved: u32,
    pub bits: u64,
}
#[repr(C)]
pub(crate) struct CustodyV2 {
    pub version: u32,
    pub size: u32,
    pub begin: unsafe extern "C" fn(*const RootWord, usize) -> u64,
    pub retain: unsafe extern "C" fn(u64, *const RootWord, usize),
    pub end: unsafe extern "C" fn(u64),
    pub note_bytes: unsafe extern "C" fn(usize, usize),
}
const _: () = assert!(std::mem::size_of::<RootWord>() == 16);
const _: () = assert!(std::mem::size_of::<CustodyV2>() == 40);
struct Frame {
    token: u64,
    roots: Vec<RootWord>,
}
thread_local! {
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}
unsafe fn incoming(pointer: *const RootWord, count: usize) -> Vec<RootWord> {
    assert!(crate::gc::host_active());
    let roots = if count == 0 {
        &[]
    } else {
        assert!(!pointer.is_null());
        std::slice::from_raw_parts(pointer, count)
    };
    for word in roots {
        assert_eq!(word.reserved, 0);
        match word.kind {
            1 => crate::gc::runtime_write_barrier_root_nanbox(word.bits),
            2 => {
                assert!(
                    crate::gc::host_owns_payload(word.bits as usize),
                    "native Wasm context must be exactly owned"
                );
                crate::gc::runtime_write_barrier_root_raw_ptr(word.bits as *const u8);
            }
            _ => panic!("invalid typed Wasm root kind"),
        }
    }
    roots.to_vec() // System scratch; cannot re-enter managed allocator/JS.
}
unsafe extern "C" fn begin(pointer: *const RootWord, count: usize) -> u64 {
    let roots = incoming(pointer, count);
    let token = NEXT.with(|next| {
        let token = next.get();
        next.set(token.checked_add(1).expect("Wasm root token exhausted"));
        token
    });
    FRAMES.with(|frames| frames.borrow_mut().push(Frame { token, roots }));
    token
}
unsafe extern "C" fn retain(token: u64, pointer: *const RootWord, count: usize) {
    let roots = incoming(pointer, count);
    FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        let frame = frames
            .iter_mut()
            .find(|frame| frame.token == token)
            .expect("active Wasm call token");
        frame.roots.extend(roots);
    });
}
unsafe extern "C" fn end(token: u64) {
    FRAMES.with(|frames| {
        assert_eq!(
            frames.borrow_mut().pop().expect("active Wasm frame").token,
            token
        )
    });
}
unsafe extern "C" fn note_bytes(allocated: usize, freed: usize) {
    assert!(crate::gc::host_active());
    if allocated != 0 {
        crate::gc::gc_note_external_side_alloc(allocated);
    }
    if freed != 0 {
        crate::gc::gc_note_external_side_free(freed);
    }
}
pub(crate) static BRIDGE: CustodyV2 = CustodyV2 {
    version: 2,
    size: 40,
    begin,
    retain,
    end,
    note_bytes,
};
pub(crate) const SCANNER: &str = "crate::native_wasm::custody::scan";
pub(crate) fn scan(visitor: &mut RuntimeRootVisitor<'_>) {
    FRAMES.with(|frames| {
        for frame in frames.borrow_mut().iter_mut() {
            for word in &mut frame.roots {
                match word.kind {
                    1 => {
                        visitor.visit_nanbox_u64_slot(&mut word.bits);
                    }
                    2 => {
                        let mut payload = word.bits as usize;
                        visitor.visit_usize_slot(&mut payload);
                        word.bits = payload as u64;
                    }
                    _ => unreachable!(),
                }
            }
        }
    });
}
/// A refresh replaced a published edge bag while native Wasm frames are active.
/// Those frames may still hold (in VM locals) references that the old bag kept
/// alive and the new graph no longer reaches, so the old bag stays rooted until
/// the OUTERMOST active frame ends. Returns false when no frame is active.
pub(crate) fn retain_superseded(bits: u64) -> bool {
    FRAMES.with(|frames| {
        let mut frames = frames.borrow_mut();
        let Some(outermost) = frames.first_mut() else {
            return false;
        };
        crate::gc::runtime_write_barrier_root_nanbox(bits);
        outermost.roots.push(RootWord {
            kind: 1,
            reserved: 0,
            bits,
        });
        true
    })
}
pub(crate) fn quiescent() -> bool {
    FRAMES.with(|frames| frames.borrow().is_empty())
}
