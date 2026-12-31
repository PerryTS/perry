//! A response body that is a file (`respondWithFile()`, `respondWithFD()`).
//!
//! One piece of a file at a time is read on the blocking pool, and the next one
//! only once the peer's window took most of the last and the queue of the socket
//! has room, too. The record of the stream owns the file, so whatever ends the
//! stream closes it.

use std::io;
use std::sync::Arc;

use perry_ffi::{file::FileReader, pool};

use super::conn::{self, H2Conn, flush};
use super::stream::{
    HIGH_WATER_MARK, INTERNAL_ERROR, index_of, maybe_drain, on_reset, pump_stream,
};
use super::target::Target;

const PIECE: u64 = 64 * 1024;
/// The most that is read for one connection at a time.
const BUDGET: usize = 4 * PIECE as usize;

/// The reads of a connection for all its files.
#[derive(Default)]
pub(crate) struct FileReads {
    /// Bytes, also those of streams that ended meanwhile.
    pub(super) under_way: usize,
    /// The stream that had the last turn.
    last: u32,
    active: bool,
}

pub(crate) struct FileBody {
    source: Arc<FileReader>,
    /// `None` reads where the file stands, as a pipe has to be.
    position: Option<u64>,
    /// `None` reads to the end.
    left: Option<u64>,
    reading: bool,
}

impl FileBody {
    pub(super) fn new(source: FileReader, position: Option<u64>, left: Option<u64>) -> Self {
        Self {
            source: Arc::new(source),
            position,
            left,
            reading: false,
        }
    }
}

/// The body of `h2_id` is `left` bytes of `source`. The stream fails without a
/// source.
pub(crate) fn send_file(
    target: Target,
    h2_id: u32,
    source: Option<FileReader>,
    position: Option<u64>,
    left: Option<u64>,
) {
    conn::with_owned(target, |conn| {
        // A head can end the stream.
        let Some(i) = index_of(conn, h2_id).filter(|i| !conn.streams[*i].local_end) else {
            return;
        };
        match source {
            None => fail(conn, h2_id),
            Some(_) if left == Some(0) => {
                conn.streams[i].outbox_end = true;
                pump_stream(conn, i);
            }
            Some(source) => {
                conn.streams[i].file = Some(FileBody::new(source, position, left));
                return;
            }
        }
        flush(conn);
    });
    maybe_drain(target);
    read_files(target);
}

/// Read the next pieces of the files, one for each stream that has room. The
/// connection reads nothing while its socket has much to send, and at most
/// [`BUDGET`] at a time; the streams take turns. Every write that ends and every
/// piece that arrives asks again.
pub(super) fn read_files(target: Target) {
    let begins = conn::with_owned(target, |conn| {
        let waits = conn.streams.iter().any(|stream| stream.file.is_some());
        waits && !std::mem::replace(&mut conn.file_reads.active, true)
    });
    if begins != Some(true) {
        return;
    }
    // A job that no pool takes runs in here, and makes room for the next.
    while target.queued_bytes() <= HIGH_WATER_MARK {
        let due = conn::with_owned(target, next_pieces).unwrap_or_default();
        if due.is_empty() {
            break;
        }
        for piece in due {
            read_piece(target, piece);
        }
    }
    conn::with_owned(target, |conn| conn.file_reads.active = false);
}

pub(super) struct Piece {
    pub(super) h2_id: u32,
    source: Arc<FileReader>,
    position: Option<u64>,
    amount: usize,
}

pub(super) fn next_pieces(conn: &mut H2Conn) -> Vec<Piece> {
    let last = conn.file_reads.last;
    let ready = conn.streams.iter().enumerate().filter(|(_, stream)| {
        let has_room = stream.outbox.len() <= HIGH_WATER_MARK;
        has_room && stream.file.as_ref().is_some_and(|file| !file.reading)
    });
    let mut turns: Vec<_> = ready
        .map(|(i, stream)| (stream.h2_id <= last, stream.h2_id, i))
        .collect();
    turns.sort_unstable();
    let mut due = Vec::new();
    for (_, h2_id, i) in turns {
        let Some(file) = conn.streams[i].file.as_mut() else {
            continue;
        };
        let amount = file.left.unwrap_or(PIECE).min(PIECE) as usize;
        if conn.file_reads.under_way + amount > BUDGET {
            break;
        }
        conn.file_reads.under_way += amount;
        conn.file_reads.last = h2_id;
        file.reading = true;
        due.push(Piece {
            h2_id,
            source: file.source.clone(),
            position: file.position,
            amount,
        });
    }
    due
}

fn read_piece(target: Target, piece: Piece) {
    let Piece {
        h2_id,
        source,
        position,
        amount,
    } = piece;
    let reader = source.clone();
    let owner = std::thread::current().id();
    pool::submit_or_run_inline(
        move || {
            // A job that the pool refused must not wait on the program's thread.
            if std::thread::current().id() == owner && reader.may_wait() {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            reader.read(position, amount)
        },
        move |outcome| {
            let piece = match outcome {
                pool::Outcome::Done(piece) => piece,
                _ => Err(io::ErrorKind::Other.into()),
            };
            conn::with_owned(target, |conn| {
                let under_way = &mut conn.file_reads.under_way;
                *under_way = under_way.saturating_sub(amount);
            });
            arrived(target, h2_id, &source, piece);
            read_files(target);
        },
    );
}

fn arrived(target: Target, h2_id: u32, source: &Arc<FileReader>, piece: io::Result<Vec<u8>>) {
    let response = conn::with_owned(target, |conn| {
        // The stream may be gone by now.
        let reads = |file: &FileBody| Arc::ptr_eq(&file.source, source);
        let i =
            index_of(conn, h2_id).filter(|i| conn.streams[*i].file.as_ref().is_some_and(reads))?;
        let response = conn.streams[i].response_handle;
        match piece {
            Ok(piece) => {
                take_piece(conn, i, piece);
                pump_stream(conn, i);
            }
            Err(_) => fail(conn, h2_id),
        }
        flush(conn);
        Some(response)
    });
    if let Some(response) = response.flatten() {
        crate::server::http2_server::server_stream::restart_timer(response);
        maybe_drain(target);
    }
}

fn take_piece(conn: &mut H2Conn, i: usize, piece: Vec<u8>) {
    let stream = &mut conn.streams[i];
    let Some(file) = stream.file.as_mut() else {
        return;
    };
    let len = piece.len() as u64;
    file.reading = false;
    file.position = file.position.map(|position| position + len);
    file.left = file.left.map(|left| left.saturating_sub(len));
    if len == 0 || file.left == Some(0) {
        stream.file = None;
        stream.outbox_end = true;
    }
    if stream.outbox.is_empty() {
        stream.outbox = piece.into();
    } else {
        stream.outbox.push(&piece);
    }
}

/// As in Node, the peer hears of a file that cannot be read as a reset.
fn fail(conn: &mut H2Conn, h2_id: u32) {
    if let Some(core) = conn.core.as_mut() {
        let _ = core.reset(h2_id, INTERNAL_ERROR);
    }
    on_reset(conn, h2_id, INTERNAL_ERROR);
}
