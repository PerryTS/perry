//! Remote image loading shared by `image` and `image_gallery`: a fixed worker
//! pool fetches and decodes, and only the final `apply` runs on the main thread.

use objc2::msg_send;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};

const WORKERS: usize = 4;
const TIMEOUT_SECS: f64 = 30.0;

type Job = Box<dyn FnOnce() + Send>;

pub(super) struct Pool {
    tx: Sender<Job>,
}

impl Pool {
    pub(super) fn new(workers: usize) -> Pool {
        let (tx, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..workers {
            let rx = rx.clone();
            std::thread::spawn(move || loop {
                let job = rx.lock().unwrap().recv();
                match job {
                    Ok(job) => {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    }
                    Err(_) => break,
                }
            });
        }
        Pool { tx }
    }

    pub(super) fn submit(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.tx.send(Box::new(job));
    }
}

struct SendBox<T>(T);
// The wrapped Objective-C objects are only touched by one thread at a time.
unsafe impl<T> Send for SendBox<T> {}

unsafe extern "C" {
    static _dispatch_main_q: std::ffi::c_void;
    fn dispatch_async_f(
        queue: *const std::ffi::c_void,
        context: *mut std::ffi::c_void,
        work: unsafe extern "C" fn(*mut std::ffi::c_void),
    );
}

fn run_on_main(f: impl FnOnce() + Send + 'static) {
    unsafe extern "C" fn trampoline(ctx: *mut std::ffi::c_void) {
        let f = unsafe { Box::from_raw(ctx as *mut Job) };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    }
    let job: Box<Job> = Box::new(Box::new(f));
    unsafe {
        dispatch_async_f(
            &_dispatch_main_q as *const _,
            Box::into_raw(job) as *mut std::ffi::c_void,
            trampoline,
        );
    }
}

/// Fetch and decode `url` on a pool worker (30 s timeout), then call `apply`
/// on the main thread with the decoded `NSImage`. Failures call nothing.
pub(in crate::widgets) fn load(url: String, apply: impl FnOnce(*mut AnyObject) + Send + 'static) {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool::new(WORKERS)).submit(move || {
        let Some((data, rep)) = autoreleasepool(|_| unsafe { fetch_decode(&url) }) else {
            return;
        };
        let (data, rep) = (SendBox(data), rep.map(SendBox));
        run_on_main(move || unsafe {
            let (data, rep) = (data, rep);
            let Some(img_cls) = AnyClass::get(c"NSImage") else {
                return;
            };
            let img: *mut AnyObject = msg_send![img_cls, alloc];
            let img: *mut AnyObject = match &rep {
                Some(rep) => {
                    let size: objc2_core_foundation::CGSize = msg_send![&*rep.0, size];
                    let img: *mut AnyObject = msg_send![img, initWithSize: size];
                    if !img.is_null() {
                        let _: () = msg_send![img, addRepresentation: &*rep.0];
                    }
                    img
                }
                // Vector and multi-rep data (PDF, EPS, SVG, ICNS) has no single bitmap rep; NSImage decodes it here.
                None => msg_send![img, initWithData: &*data.0],
            };
            if img.is_null() {
                return;
            }
            apply(img);
            let _: () = msg_send![img, release];
        });
    });
}

/// The fetched bytes, and their bitmap rep already decoded when the data is one raster image.
unsafe fn fetch_decode(url: &str) -> Option<(Retained<AnyObject>, Option<Retained<AnyObject>>)> {
    unsafe {
        let ns = NSString::from_str(url);
        let nsurl: *mut AnyObject = msg_send![AnyClass::get(c"NSURL")?, URLWithString: &*ns];
        if nsurl.is_null() {
            return None;
        }
        let req: *mut AnyObject = msg_send![
            AnyClass::get(c"NSURLRequest")?,
            requestWithURL: nsurl,
            cachePolicy: 0usize,
            timeoutInterval: TIMEOUT_SECS
        ];
        let data: Option<Retained<AnyObject>> = msg_send![
            AnyClass::get(c"NSURLConnection")?,
            sendSynchronousRequest: req,
            returningResponse: std::ptr::null_mut::<*mut AnyObject>(),
            error: std::ptr::null_mut::<*mut AnyObject>()
        ];
        let data = data?;
        let reps: Option<Retained<AnyObject>> =
            msg_send![AnyClass::get(c"NSBitmapImageRep")?, imageRepsWithData: &*data];
        // Several reps (ICNS, multi-page TIFF) must all reach the NSImage, so they take the main-thread path.
        let rep: Option<Retained<AnyObject>> = match reps {
            Some(reps)
                if {
                    let n: usize = msg_send![&*reps, count];
                    n == 1
                } =>
            {
                msg_send![&*reps, firstObject]
            }
            _ => None,
        };
        if let Some(rep) = &rep {
            // Touching the pixel buffer forces the decode onto this thread.
            let _: *const u8 = msg_send![&**rep, bitmapData];
        }
        Some((data, rep))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    #[test]
    fn pool_never_runs_more_than_its_worker_count() {
        let pool = Pool::new(2);
        let (running, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (done_tx, done_rx) = channel();
        for _ in 0..8 {
            let (running, peak, done_tx) = (running.clone(), peak.clone(), done_tx.clone());
            pool.submit(move || {
                let now = running.fetch_add(1, SeqCst) + 1;
                peak.fetch_max(now, SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(20));
                running.fetch_sub(1, SeqCst);
                done_tx.send(()).unwrap();
            });
        }
        for _ in 0..8 {
            done_rx.recv().unwrap();
        }
        assert!(peak.load(SeqCst) <= 2);
    }

    #[test]
    fn only_a_single_raster_image_is_decoded_on_the_worker() {
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
        autoreleasepool(|_| unsafe {
            let (_, rep) = fetch_decode(png).expect("a PNG loads");
            let rep = rep.expect("a PNG has one bitmap rep");
            let wide: isize = msg_send![&*rep, pixelsWide];
            assert_eq!(wide, 1);

            let (data, rep) = fetch_decode("data:application/pdf,%25PDF-1.4").expect("bytes load");
            let length: usize = msg_send![&*data, length];
            assert_eq!((length, rep.is_none()), (8, true));

            assert!(fetch_decode("file:///perry/no/such/image.png").is_none());
        });
    }
}
