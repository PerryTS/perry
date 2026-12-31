/// What the runtime answers for a file that a binding reads by itself. It fills
/// the fields of one kind of source and leaves the others.
#[repr(C)]
#[derive(Debug)]
pub struct FileSource {
    /// A second descriptor or Windows handle, which the binding closes.
    pub handle: isize,
    /// An embedded asset, which lives as long as the program.
    pub bytes: *const u8,
    pub len: usize,
    /// Where the program's descriptor of the asset stands.
    pub position: u64,
}

impl FileSource {
    pub const EMPTY: Self = Self {
        handle: 0,
        bytes: core::ptr::null(),
        len: 0,
        position: 0,
    };
}
