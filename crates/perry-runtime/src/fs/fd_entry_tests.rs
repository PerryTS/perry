//! Writes of a descriptor entry.
use super::*;

#[test]
fn a_run_of_writes_at_a_position_leaves_the_file_where_it_stands() {
    let path = std::env::temp_dir().join(format!("perry-writer-at-{}", std::process::id()));
    fs::write(&path, "0123456789").unwrap();
    let file = fs::OpenOptions::new().read(true).write(true).open(&path);
    let mut entry = FdEntry::from(file.unwrap());
    entry.seek(SeekFrom::Start(1)).unwrap();

    let mut out = entry.writer_at(Some(4));
    let slices = [b"".as_slice(), b"AB", b"C"].map(io::IoSlice::new);
    // One call takes the first slice that has bytes, as a short write does.
    assert_eq!(out.write_vectored(&slices).unwrap(), 2);
    out.write_all(b"CD").unwrap();
    assert_eq!(out.written(), 4);
    assert_eq!(entry.stream_position().unwrap(), 1);

    let mut out = entry.writer_at(None);
    // Windows has no gathering write, so its call takes one slice.
    let taken = if cfg!(windows) { 2 } else { 3 };
    assert_eq!(out.write_vectored(&slices).unwrap(), taken);
    out.write_all(&b"ABC"[taken..]).unwrap();
    assert_eq!(out.written(), 3);
    assert_eq!(entry.stream_position().unwrap(), 4);

    assert_eq!(fs::read(&path).unwrap(), b"0ABCABCD89");
    fs::remove_file(&path).unwrap();
}
