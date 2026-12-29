//! TTY module — Phase 3 of #347.
//!
//! Provides:
//!   - `tty.isatty(fd)` — bool (libc::isatty / GetConsoleMode probe on the
//!     std handle on Windows)
//!   - `process.std{in,out,err}.isTTY` — same as isatty(0/1/2)
//!   - `process.stdout.columns` / `.rows` — terminal dimensions via
//!     TIOCGWINSZ on Unix / GetConsoleScreenBufferInfo on Windows
//!   - `process.stdout.on('resize', cb)` — SIGWINCH handler that fires
//!     the registered callback when the terminal is resized (Unix only;
//!     Windows has no SIGWINCH — resize events need event-loop polling
//!     and are not wired up yet)
//!
//! All calls are synchronous and return `undefined` when stdout isn't a
//! TTY. The resize event handler is async-signal-safe (only sets an
//! atomic flag); the actual callback dispatch happens on the next
//! event-loop tick via `js_tty_resize_drain()`.

use crate::closure::{ClosureHeader, js_closure_call0};
use crate::object::ObjectHeader;
use crate::string::StringHeader;
use crate::value::{JSValue, TAG_FALSE, TAG_TRUE, TAG_UNDEFINED};

use std::cell::RefCell;
#[cfg(unix)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

// ---------------------------------------------------------------------------
// Cross-thread state
// ---------------------------------------------------------------------------

/// Set by the SIGWINCH handler; cleared by the drain on each tick. The
/// handler is async-signal-safe (this is the only thing it touches).
static RESIZE_PENDING: AtomicBool = AtomicBool::new(false);
/// Cached last-known columns/rows. Re-read on every Columns/Rows call,
/// but the SIGWINCH handler also caches the new value here so the
/// drain sees up-to-date dimensions.
static CACHED_COLS: AtomicI32 = AtomicI32::new(0);
static CACHED_ROWS: AtomicI32 = AtomicI32::new(0);
/// Whether SIGWINCH has been installed yet (idempotent install).
static SIGWINCH_INSTALLED: AtomicBool = AtomicBool::new(false);
static TTY_PROTOTYPES_INITIALIZED: AtomicBool = AtomicBool::new(false);

pub const CLASS_ID_TTY_READ_STREAM: u32 = 0xFFFF_0084;
pub const CLASS_ID_TTY_WRITE_STREAM: u32 = 0xFFFF_0085;

const TAG_TRUE_F64: f64 = f64::from_bits(TAG_TRUE);
const TAG_FALSE_F64: f64 = f64::from_bits(TAG_FALSE);
const TAG_UNDEFINED_F64: f64 = f64::from_bits(TAG_UNDEFINED);

#[cfg(unix)]
static RAW_MODE_SAVED: Mutex<Option<libc::termios>> = Mutex::new(None);

thread_local! {
    /// Callback for `process.stdout.on('resize', cb)`. Stored on main
    /// thread; only touched by the drain (which runs on main).
    ///
    /// **This is a GC root, and must stay one (#7231).** `register_resize_callback`
    /// is a NATIVE slot that bypasses the (rooted) EventEmitter listener
    /// array, so this is the only reference to the closure. Before
    /// `scan_tty_resize_callback_root_mut`, a collection between registration
    /// and the first SIGWINCH left `js_closure_call0` calling a reclaimed or
    /// relocated `ClosureHeader*`.
    static RESIZE_CALLBACK: RefCell<Option<i64>> = const { RefCell::new(None) };
}

/// Root + rewrite the `process.stdout.on('resize')` callback closure.
pub(crate) fn scan_tty_resize_callback_root_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    RESIZE_CALLBACK.with(|cell| {
        if let Some(cb) = cell.borrow_mut().as_mut() {
            visitor.visit_i64_slot(cb);
        }
    });
}

// ---------------------------------------------------------------------------
// Per-platform isatty + winsize
// ---------------------------------------------------------------------------

#[cfg(unix)]
fn isatty_impl(fd: i32) -> bool {
    // An embedded agent's descriptors are host pipes, never its terminal.
    if crate::agent_state::stdio::is_agent() {
        return false;
    }
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("tty.isatty", &format!("{:?}", (fd,)), || {
            crate::effect!(host_read, tty);
            unsafe { libc::isatty(fd) != 0 }
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            crate::effect!(host_read, tty);
            unsafe { libc::isatty(fd) != 0 }
        }
    }
}

#[cfg(unix)]
fn winsize_impl(fd: i32) -> Option<(i32, i32)> {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("tty.winsize", &format!("{:?}", (fd,)), || {
            crate::effect!(host_read, tty);
            unsafe {
                let mut ws: libc::winsize = std::mem::zeroed();
                if libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0 && ws.ws_row > 0
                {
                    Some((ws.ws_col as i32, ws.ws_row as i32))
                } else {
                    None
                }
            }
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            crate::effect!(host_read, tty);
            unsafe {
                let mut ws: libc::winsize = std::mem::zeroed();
                if libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0 && ws.ws_row > 0
                {
                    Some((ws.ws_col as i32, ws.ws_row as i32))
                } else {
                    None
                }
            }
        }
    }
}

#[cfg(windows)]
fn isatty_impl(fd: i32) -> bool {
    // An embedded agent's descriptors are host pipes, never its terminal.
    if crate::agent_state::stdio::is_agent() {
        return false;
    }
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("tty.isatty", &format!("{:?}", (fd,)), || {
            crate::effect!(host_read, tty);
            // A std handle counts as a TTY when `GetConsoleMode` succeeds on it —
            // the same probe `std::io::IsTerminal` uses (see `builtins/console.rs`)
            // and the same criterion libuv uses to classify a handle as `UV_TTY`.
            // Piped/redirected handles fail the probe → false, matching Node.
            crate::win_console::is_console_fd(fd)
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        crate::effect!(host_read, tty);
        // A std handle counts as a TTY when `GetConsoleMode` succeeds on it —
        // the same probe `std::io::IsTerminal` uses (see `builtins/console.rs`)
        // and the same criterion libuv uses to classify a handle as `UV_TTY`.
        // Piped/redirected handles fail the probe → false, matching Node.
        crate::win_console::is_console_fd(fd)
    }
}

#[cfg(windows)]
fn winsize_impl(fd: i32) -> Option<(i32, i32)> {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("tty.winsize", &format!("{:?}", (fd,)), || {
            crate::effect!(host_read, tty);
            // GetConsoleScreenBufferInfo srWindow extents (right-left+1,
            // bottom-top+1) for the stdout/stderr console handle.
            crate::win_console::window_size(fd)
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        crate::effect!(host_read, tty);
        // GetConsoleScreenBufferInfo srWindow extents (right-left+1,
        // bottom-top+1) for the stdout/stderr console handle.
        crate::win_console::window_size(fd)
    }
}

#[cfg(not(any(unix, windows)))]
fn isatty_impl(_fd: i32) -> bool {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("tty.isatty", &format!("{:?}", (fd,)), || {
            crate::effect!(host_read, tty);
            false
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        crate::effect!(host_read, tty);
        false
    }
}

#[cfg(not(any(unix, windows)))]
fn winsize_impl(_fd: i32) -> Option<(i32, i32)> {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("tty.winsize", &format!("{:?}", (fd,)), || {
            crate::effect!(host_read, tty);
            None
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        crate::effect!(host_read, tty);
        None
    }
}

pub(crate) fn is_tty_fd(fd: i32) -> bool {
    isatty_impl(fd)
}

fn validate_fd_number(fd: f64) -> i32 {
    if !fd.is_finite() || fd < 0.0 || fd.fract() != 0.0 {
        throw_invalid_fd(fd);
    }
    fd as i32
}

fn tty_isatty_fd_arg(value: f64) -> Option<i32> {
    let js_value = JSValue::from_bits(value.to_bits());
    if !js_value.is_number() {
        return None;
    }

    let fd = js_value.as_number();
    if !fd.is_finite() || fd < 0.0 || fd.fract() != 0.0 || fd > i32::MAX as f64 {
        return None;
    }
    Some(fd as i32)
}

#[cfg(unix)]
fn write_stream_fd_type_supported(fd: i32) -> bool {
    unsafe {
        let mut stat: libc::stat = std::mem::zeroed();
        if libc::fstat(fd, &mut stat) != 0 {
            return false;
        }
        let file_type = stat.st_mode & libc::S_IFMT;
        file_type == libc::S_IFIFO || file_type == libc::S_IFSOCK
    }
}

#[cfg(not(unix))]
fn write_stream_fd_type_supported(_fd: i32) -> bool {
    false
}

fn can_init_write_stream_fd(fd: i32) -> bool {
    is_tty_fd(fd) || write_stream_fd_type_supported(fd)
}

fn validate_tty_read_fd(fd: f64) -> i32 {
    let fd_i = validate_fd_number(fd);
    if !is_tty_fd(fd_i) {
        throw_tty_init_failed();
    }
    fd_i
}

fn validate_tty_write_fd(fd: f64) -> i32 {
    let fd_i = validate_fd_number(fd);
    if !can_init_write_stream_fd(fd_i) {
        throw_tty_init_failed();
    }
    fd_i
}

fn js_bool(value: bool) -> f64 {
    if value { TAG_TRUE_F64 } else { TAG_FALSE_F64 }
}

fn ptr_value(ptr: *mut ObjectHeader) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *const u8).bits())
}

fn named_key(name: &[u8]) -> *mut StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

pub(crate) fn heap_object_ptr(value: f64) -> Option<*mut ObjectHeader> {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return None;
    }
    let ptr = jsval.as_pointer::<u8>();
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    unsafe {
        let gc_header = ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_object!((*gc_header).obj_type) {
            Some(ptr as *mut ObjectHeader)
        } else {
            None
        }
    }
}

fn this_value(this: crate::closure::JsThis) -> f64 {
    this.as_f64()
}

fn this_object(this: crate::closure::JsThis) -> Option<*mut ObjectHeader> {
    heap_object_ptr(this_value(this))
}

fn fd_from_object(obj: *mut ObjectHeader) -> Option<i32> {
    let fd = crate::object::js_object_get_field_by_name_f64(obj, named_key(b"fd"));
    let jsval = JSValue::from_bits(fd.to_bits());
    if jsval.is_number() && fd.is_finite() && fd.fract() == 0.0 {
        return Some(fd as i32);
    }
    None
}

fn current_fd(default_fd: i32, this: crate::closure::JsThis) -> i32 {
    this_object(this)
        .and_then(fd_from_object)
        .unwrap_or(default_fd)
}

fn this_has_fd(this: crate::closure::JsThis) -> bool {
    this_object(this).and_then(fd_from_object).is_some()
}

fn value_to_string(value: f64) -> Option<String> {
    crate::builtins::jsvalue_string_content(value)
}

fn event_name_from_value(value: f64) -> Option<String> {
    value_to_string(value)
}

fn callback_ptr_from_value(value: f64) -> i64 {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return 0;
    }
    (value.to_bits() & crate::value::POINTER_MASK) as i64
}

// ---------------------------------------------------------------------------
// SIGWINCH handler (Unix only)
// ---------------------------------------------------------------------------

/// Called from the shared SIGWINCH handler (`os::signal::process_signal_handler`).
/// Async-signal-safe: ONLY set the atomic flag. Don't do ioctl here, don't
/// touch JS state, don't allocate. The drain reads the flag and does the real
/// work on the next event-loop tick.
#[cfg(unix)]
pub(crate) fn note_window_change() {
    RESIZE_PENDING.store(true, Ordering::Release);
}

#[cfg(unix)]
fn install_sigwinch() {
    if SIGWINCH_INSTALLED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        // The process-signal handler, so `process.on("SIGWINCH")` and this
        // resize source never replace each other's disposition.
        sa.sa_sigaction = crate::os::signal::process_signal_handler as *const () as usize;
        // SA_RESTART so a stray SIGWINCH during a `read` doesn't return
        // EINTR — important for the readline byte-mode reader.
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGWINCH, &sa, std::ptr::null_mut());
    }
}

#[cfg(not(unix))]
fn install_sigwinch() {}

#[cfg(unix)]
fn set_fd_raw_mode(fd: i32, enabled: bool) -> bool {
    unsafe {
        if enabled {
            let mut current: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut current) != 0 {
                return false;
            }
            {
                let mut saved = RAW_MODE_SAVED.lock().unwrap();
                if saved.is_none() {
                    *saved = Some(current);
                }
            }
            let mut raw = current;
            raw.c_iflag &= !(libc::IGNBRK
                | libc::BRKINT
                | libc::PARMRK
                | libc::ISTRIP
                | libc::INLCR
                | libc::IGNCR
                | libc::ICRNL
                | libc::IXON);
            // Preserve output processing (including OPOST/ONLCR): raw input
            // must not break newline rendering on a shared terminal (#13644).
            raw.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ICANON | libc::ISIG | libc::IEXTEN);
            raw.c_cflag &= !(libc::CSIZE | libc::PARENB);
            raw.c_cflag |= libc::CS8;
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            libc::tcsetattr(fd, libc::TCSANOW, &raw) == 0
        } else {
            let saved = RAW_MODE_SAVED.lock().unwrap();
            if let Some(termios) = saved.as_ref() {
                libc::tcsetattr(fd, libc::TCSANOW, termios) == 0
            } else {
                true
            }
        }
    }
}

#[cfg(windows)]
fn set_fd_raw_mode(fd: i32, enabled: bool) -> bool {
    // Only the console *input* handle can be flipped raw on Windows, and
    // fd 0 is the only fd that maps to it via GetStdHandle. The shared
    // helper mirrors the readline.rs / tui/input.rs flag handling (#406):
    // clear ENABLE_{LINE,ECHO,PROCESSED}_INPUT, set
    // ENABLE_VIRTUAL_TERMINAL_INPUT so arrow keys arrive as ANSI
    // `\x1b[A..D`, save the cooked mode on first enable, restore on
    // disable. Fails (returns false) when stdin is piped/redirected.
    if fd != 0 {
        return false;
    }
    crate::win_console::set_stdin_raw(enabled)
}

#[cfg(not(any(unix, windows)))]
fn set_fd_raw_mode(_fd: i32, _enabled: bool) -> bool {
    false
}

// ---------------------------------------------------------------------------
// Public FFI
// ---------------------------------------------------------------------------

/// `tty.isatty(fd)` — return 1 if the fd refers to a terminal.
#[unsafe(no_mangle)]
pub extern "C" fn js_tty_isatty(fd: f64) -> f64 {
    let Some(fd_i) = tty_isatty_fd_arg(fd) else {
        return TAG_FALSE_F64;
    };
    if isatty_impl(fd_i) {
        TAG_TRUE_F64
    } else {
        TAG_FALSE_F64
    }
}

#[derive(Clone, Copy)]
struct ColorEnv<'a> {
    object: Option<*const ObjectHeader>,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl ColorEnv<'_> {
    fn from_value(value: f64) -> Self {
        Self {
            object: heap_object_ptr(value).map(|p| p as *const ObjectHeader),
            _marker: std::marker::PhantomData,
        }
    }

    fn process() -> Self {
        Self {
            object: None,
            _marker: std::marker::PhantomData,
        }
    }

    fn get(&self, name: &str) -> Option<String> {
        if let Some(obj) = self.object {
            let value =
                crate::object::js_object_get_field_by_name_f64(obj, named_key(name.as_bytes()));
            let jsval = JSValue::from_bits(value.to_bits());
            if jsval.is_undefined() || jsval.is_null() {
                return None;
            }
            if let Some(s) = value_to_string(value) {
                return Some(s);
            }
            if jsval.is_bool() {
                return Some(jsval.as_bool().to_string());
            }
            if jsval.is_number() && value.is_finite() {
                return Some(value.to_string());
            }
            return Some("[object Object]".to_string());
        }
        crate::agent_state::env::std_var(name).ok()
    }
}

fn color_depth_from_lookup<F>(mut get: F) -> u8
where
    F: FnMut(&str) -> Option<String>,
{
    let has = |name: &str, get: &mut F| get(name).is_some();

    if let Some(force) = get("FORCE_COLOR") {
        return match force.as_str() {
            "" | "1" | "true" => 4,
            "2" => 8,
            "3" => 24,
            _ => 1,
        };
    }

    if has("NODE_DISABLE_COLORS", &mut get)
        || has("NO_COLOR", &mut get)
        || get("TERM").as_deref() == Some("dumb")
    {
        return 1;
    }

    if has("TMUX", &mut get) {
        return 24;
    }

    if has("TF_BUILD", &mut get) && has("AGENT_NAME", &mut get) {
        return 4;
    }

    if has("CI", &mut get) {
        if has("CIRCLECI", &mut get)
            || has("GITEA_ACTIONS", &mut get)
            || has("GITHUB_ACTIONS", &mut get)
        {
            return 24;
        }
        if has("APPVEYOR", &mut get)
            || has("BUILDKITE", &mut get)
            || has("DRONE", &mut get)
            || has("GITLAB_CI", &mut get)
            || has("TRAVIS", &mut get)
        {
            return 8;
        }
        if get("CI_NAME").as_deref() == Some("codeship") {
            return 8;
        }
        return 1;
    }

    if let Some(teamcity) = get("TEAMCITY_VERSION") {
        let mut parts = teamcity.split('.');
        let major = parts
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let minor = parts
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        return if major > 9 || (major == 9 && minor >= 1) {
            4
        } else {
            1
        };
    }

    match get("TERM_PROGRAM").as_deref() {
        Some("iTerm.app") => {
            if get("TERM_PROGRAM_VERSION")
                .as_deref()
                .is_some_and(|version| {
                    version.starts_with("0.")
                        || version.starts_with("1.")
                        || version.starts_with("2.")
                })
            {
                return 8;
            }
            return 24;
        }
        Some("HyperTerm") | Some("MacTerm") => return 24,
        Some("Apple_Terminal") => return 8,
        _ => {}
    }

    if matches!(get("COLORTERM").as_deref(), Some("truecolor" | "24bit")) {
        return 24;
    }

    if let Some(term) = get("TERM") {
        let term_lower = term.to_ascii_lowercase();
        if term_lower.contains("truecolor") {
            return 24;
        }
        if term_lower.starts_with("xterm-256") {
            return 8;
        }
        let exact_depth = match term_lower.as_str() {
            "eterm" | "cons25" | "console" | "cygwin" | "dtterm" | "gnome" | "hurd" | "jfbterm"
            | "konsole" | "kterm" | "mlterm" | "putty" | "st" => Some(4),
            "mosh" | "rxvt-unicode-24bit" | "terminator" | "xterm-kitty" => Some(24),
            _ => None,
        };
        if let Some(depth) = exact_depth {
            return depth;
        }
        if term_lower.contains("ansi")
            || term_lower.contains("color")
            || term_lower.contains("linux")
            || term_lower.contains("direct")
            || term_lower.starts_with("rxvt")
            || term_lower.starts_with("screen")
            || term_lower.starts_with("xterm")
            || term_lower.starts_with("vt100")
            || term_lower.starts_with("vt220")
            || (term_lower.starts_with("con") && term_lower.contains('x'))
        {
            return 4;
        }
    }

    if get("COLORTERM").is_some() {
        return 4;
    }

    1
}

fn color_depth_for_env(env: ColorEnv<'_>) -> u8 {
    color_depth_from_lookup(|name| env.get(name))
}

/// Whether text styled for `process.stdout` gets its escapes: node's
/// `shouldColorize(process.stdout)`. With `FORCE_COLOR` set it is
/// `getColorDepth() > 2`, whatever stdout is; otherwise stdout must be a tty
/// and `getColorDepth() > 2`. So `FORCE_COLOR=""` colours (depth 16), and
/// `NO_COLOR`, `NODE_DISABLE_COLORS` and `TERM=dumb` give depth 2 unless
/// `FORCE_COLOR` is set. One funnel: the SNAP guard computes the same bit at
/// startup that the run computes here (DESIGN27 §3 member 6).
pub(crate) fn stdout_style_bit() -> bool {
    crate::snap_funnel!(StyleBit);
    let env = ColorEnv::process();
    let forced = env.get("FORCE_COLOR").is_some();
    let depth = color_depth_for_env(env);
    let tty = forced || is_tty_fd(1);
    let bit = tty && depth > 2;
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    crate::snap_census::style_bit(bit, tty, depth);
    bit
}

fn has_colors_for_depth(count: f64, depth: u8) -> bool {
    count <= 2_f64.powi(depth as i32)
}

fn count_value(count: f64) -> Result<f64, &'static str> {
    let jsval = JSValue::from_bits(count.to_bits());
    if jsval.is_number() {
        return Ok(jsval.as_number());
    }
    Err("type")
}

fn display_number(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_string()
    } else if value == f64::INFINITY {
        "Infinity".to_string()
    } else if value == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

fn validate_color_count(count: f64) -> f64 {
    let number = match count_value(count) {
        Ok(number) => number,
        Err(_) => {
            let message = format!(
                "The \"count\" argument must be of type number. Received {}",
                crate::fs::validate::describe_received(count)
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
        }
    };
    if !number.is_finite() || number.fract() != 0.0 {
        let message = format!(
            "The value of \"count\" is out of range. It must be an integer. Received {}",
            display_number(number)
        );
        crate::fs::validate::throw_range_error_with_code(&message);
    }
    if !(2.0..=9_007_199_254_740_991.0).contains(&number) {
        let message = format!(
            "The value of \"count\" is out of range. It must be >= 2 && <= 9007199254740991. Received {}",
            display_number(number)
        );
        crate::fs::validate::throw_range_error_with_code(&message);
    }
    number
}

/// Node-compatible `tty.WriteStream.prototype.getColorDepth([env])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_get_color_depth(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    env: f64,
) -> f64 {
    let jsval = JSValue::from_bits(env.to_bits());
    let env = if jsval.is_undefined() {
        ColorEnv::process()
    } else {
        ColorEnv::from_value(env)
    };
    color_depth_for_env(env) as f64
}

/// Node-compatible `tty.WriteStream.prototype.hasColors([count][, env])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_has_colors(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    count: f64,
    env: f64,
) -> f64 {
    let count_js = JSValue::from_bits(count.to_bits());
    let env_js = JSValue::from_bits(env.to_bits());
    let (count, env) = if env_js.is_undefined()
        && (count_js.is_undefined() || (count_js.is_pointer() && heap_object_ptr(count).is_some()))
    {
        (
            16.0,
            if count_js.is_undefined() {
                ColorEnv::process()
            } else {
                ColorEnv::from_value(count)
            },
        )
    } else {
        let count = validate_color_count(count);
        (
            count,
            if env_js.is_undefined() {
                ColorEnv::process()
            } else {
                ColorEnv::from_value(env)
            },
        )
    };
    js_bool(has_colors_for_depth(count, color_depth_for_env(env)))
}

fn closure_value(info: *const crate::closure::JsFunctionInfo, name: &str, arity: u32) -> f64 {
    let closure = crate::closure::js_closure_alloc_singleton(info);
    crate::object::set_bound_native_closure_name(closure, name);
    crate::object::set_builtin_closure_length(closure as usize, arity);
    crate::value::js_nanbox_pointer(closure as i64)
}

fn ensure_tty_prototypes() {
    if TTY_PROTOTYPES_INITIALIZED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let read_keys = b"constructor\0setRawMode\0";
    let read_proto = crate::realm_decl! { birth crate::object::js_object_alloc_with_shape(
        0x7FFF_FF31,
        2,
        read_keys.as_ptr(),
        read_keys.len() as u32,
    ); realm { "node:tty.ReadStream.prototype", extends = "node:net.Socket.prototype", members = { constructor; setRawMode, attrs = writable | enumerable | configurable; }; } };
    crate::object::js_object_set_field(
        read_proto,
        1,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.ReadStream.prototype.setRawMode", constructible = true)] export crate::tty::js_tty_read_stream_set_raw_mode, 1; with_declared(1)),
                "setRawMode",
                1,
            )
            .to_bits(),
        ),
    );
    crate::object::class_prototype_object_root_store(CLASS_ID_TTY_READ_STREAM, read_proto);

    let write_keys = b"constructor\0isTTY\0getColorDepth\0hasColors\0_refreshSize\0cursorTo\0moveCursor\0clearLine\0clearScreenDown\0getWindowSize\0write\0end\0";
    let write_proto = crate::realm_decl! { birth crate::object::js_object_alloc_with_shape(
        0x7FFF_FF32,
        12,
        write_keys.as_ptr(),
        write_keys.len() as u32,
    ); realm { "node:tty.WriteStream.prototype", extends = "node:net.Socket.prototype", members = { constructor; isTTY = true, attrs = writable | enumerable | configurable; getColorDepth, attrs = writable | enumerable | configurable; hasColors, attrs = writable | enumerable | configurable; _refreshSize, attrs = writable | enumerable | configurable; cursorTo, attrs = writable | enumerable | configurable; moveCursor, attrs = writable | enumerable | configurable; clearLine, attrs = writable | enumerable | configurable; clearScreenDown, attrs = writable | enumerable | configurable; getWindowSize, attrs = writable | enumerable | configurable; write, attrs = writable | enumerable | configurable; end, attrs = writable | enumerable | configurable; }; } };
    crate::object::js_object_set_field(write_proto, 1, JSValue::from_bits(TAG_TRUE));
    crate::object::js_object_set_field(
        write_proto,
        2,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype.getColorDepth", constructible = true)] export crate::tty::js_tty_write_stream_get_color_depth, 1; with_declared(1)),
                "getColorDepth",
                1,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        3,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype.hasColors", constructible = true)] export crate::tty::js_tty_write_stream_has_colors, 2; with_declared(2)),
                "hasColors",
                2,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        4,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype._refreshSize", constructible = true)] export crate::tty::js_tty_write_stream_refresh_size, 0; with_declared(0)),
                "_refreshSize",
                0,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        5,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype.cursorTo", constructible = true)] export crate::tty::js_tty_write_stream_cursor_to, 3; with_declared(3)),
                "cursorTo",
                3,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        6,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype.moveCursor", constructible = true)] export crate::tty::js_tty_write_stream_move_cursor, 3; with_declared(3)),
                "moveCursor",
                3,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        7,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype.clearLine", constructible = true)] export crate::tty::js_tty_write_stream_clear_line, 2; with_declared(2)),
                "clearLine",
                2,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        8,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype.clearScreenDown", constructible = true)] export crate::tty::js_tty_write_stream_clear_screen_down, 1; with_declared(1)),
                "clearScreenDown",
                1,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        9,
        JSValue::from_bits(
            closure_value(
                crate::fn_info!(#[realm("node:tty.WriteStream.prototype.getWindowSize", constructible = true)] export crate::tty::js_tty_write_stream_get_window_size, 0; with_declared(0)),
                "getWindowSize",
                0,
            )
            .to_bits(),
        ),
    );
    crate::object::js_object_set_field(
        write_proto,
        10,
        JSValue::from_bits(crate::os::process_stream_write_value().to_bits()),
    );
    crate::object::js_object_set_field(
        write_proto,
        11,
        JSValue::from_bits(crate::os::process_streams::end::process_stream_end_value().to_bits()),
    );
    crate::object::class_prototype_object_root_store(CLASS_ID_TTY_WRITE_STREAM, write_proto);
}

pub(crate) fn attach_tty_constructor_prototype(constructor_value: f64, name: &str) {
    ensure_tty_prototypes();
    let (class_id, method_index, method_value) = if name == "WriteStream" {
        (CLASS_ID_TTY_WRITE_STREAM, None, None)
    } else {
        (
            CLASS_ID_TTY_READ_STREAM,
            Some(1),
            Some(closure_value(
                crate::fn_info!(js_tty_read_stream_set_raw_mode, 1; with_declared(1)),
                "setRawMode",
                1,
            )),
        )
    };
    let proto = crate::object::class_prototype_object(class_id);
    if proto.is_null() {
        return;
    }
    {
        crate::object::js_object_set_field(
            proto,
            0,
            JSValue::from_bits(constructor_value.to_bits()),
        );
        if let (Some(index), Some(value)) = (method_index, method_value) {
            crate::object::js_object_set_field(proto, index, JSValue::from_bits(value.to_bits()));
        }
    }
    crate::closure::closure_set_dynamic_prop(
        (constructor_value.to_bits() & crate::value::POINTER_MASK) as usize,
        "prototype",
        crate::value::js_nanbox_pointer(proto as i64),
    );
}

fn add_write_stream_listener_fields(obj: *mut ObjectHeader) {
    let on = tty_listener_on_value();
    let remove = tty_listener_remove_value();
    let remove_all = tty_listener_remove_all_value();
    crate::object::js_object_set_field_by_name(obj, named_key(b"on"), on);
    crate::object::js_object_set_field_by_name(obj, named_key(b"addListener"), on);
    crate::object::js_object_set_field_by_name(obj, named_key(b"once"), on);
    crate::object::js_object_set_field_by_name(obj, named_key(b"removeListener"), remove);
    crate::object::js_object_set_field_by_name(obj, named_key(b"off"), remove);
    crate::object::js_object_set_field_by_name(obj, named_key(b"removeAllListeners"), remove_all);
}

pub(crate) fn tty_listener_on_value() -> f64 {
    closure_value(
        crate::fn_info!(js_tty_write_stream_on, 2; with_declared(2)),
        "on",
        2,
    )
}

pub(crate) fn tty_listener_remove_value() -> f64 {
    closure_value(
        crate::fn_info!(js_tty_write_stream_remove_listener, 2; with_declared(2)),
        "removeListener",
        2,
    )
}

pub(crate) fn tty_listener_remove_all_value() -> f64 {
    closure_value(
        crate::fn_info!(js_tty_write_stream_remove_all_listeners, 1; with_declared(1)),
        "removeAllListeners",
        1,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_read_stream_new(fd: f64) -> f64 {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    crate::snap_census::record_input_value("native_resource.tty_stream", &fd);

    validate_tty_read_fd(fd);
    ensure_tty_prototypes();
    let keys = b"isRaw\0isTTY\0";
    let obj = crate::object::js_object_alloc_class_with_keys(
        CLASS_ID_TTY_READ_STREAM,
        0,
        2,
        keys.as_ptr(),
        keys.len() as u32,
    );
    crate::object::js_object_set_field(obj, 0, JSValue::from_bits(TAG_FALSE));
    crate::object::js_object_set_field(obj, 1, JSValue::from_bits(TAG_TRUE));
    ptr_value(obj)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_new(fd: f64) -> f64 {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    crate::snap_census::record_input_value("native_resource.tty_stream", &fd);

    validate_tty_write_fd(fd);
    ensure_tty_prototypes();
    // The inherited `write` picks its fd from the process stream singletons,
    // so a constructed stream carries its own `write` bound to its fd.
    let scope = crate::gc::RuntimeHandleScope::new();
    let write = crate::closure::js_closure_alloc(
        crate::fn_info!(js_tty_write_stream_write, 3; with_declared(3)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(write, 0, fd);
    crate::object::set_bound_native_closure_name(write, "write");
    crate::object::set_builtin_closure_length(write as usize, 3);
    let write = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(write as i64));
    let obj = crate::object::js_object_alloc_class_with_keys(
        CLASS_ID_TTY_WRITE_STREAM,
        0,
        0,
        std::ptr::null(),
        0,
    );
    crate::object::js_object_set_field_by_name(obj, named_key(b"write"), write.get_nanbox_f64());
    add_write_stream_listener_fields(obj);
    refresh_write_stream_size(obj, fd as i32);
    ptr_value(obj)
}

/// `write` of a constructed `tty.WriteStream`: writes to the fd captured at
/// construction. The default encoding of `process.stdout` is not its own.
extern "C" fn js_tty_write_stream_write(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    let fd = crate::closure::js_closure_get_capture_f64(closure, 0) as i32;
    crate::os::write_chunk_in_encoding(fd, 0, chunk, arg2, arg3)
}

pub(crate) fn is_tty_stream_instance(value: f64, class_name: &str) -> bool {
    let Some(obj) = heap_object_ptr(value) else {
        return false;
    };
    let class_id = unsafe { (*obj).class_id };
    matches!(
        (class_name, class_id),
        ("ReadStream", CLASS_ID_TTY_READ_STREAM) | ("WriteStream", CLASS_ID_TTY_WRITE_STREAM)
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_read_stream_set_raw_mode(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    mode: f64,
) -> f64 {
    let enabled = crate::value::js_is_truthy(mode) != 0;
    let fd = current_fd(0, this);
    let _ = set_fd_raw_mode(fd, enabled);
    if let Some(obj) = this_object(this) {
        crate::object::js_object_set_field_by_name(obj, named_key(b"isRaw"), js_bool(enabled));
    }
    this_value(this)
}

fn write_all_fd(fd: i32, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    if crate::agent_state::stdio::is_agent() {
        use std::io::Write;
        let stream = if fd == 2 {
            crate::agent_state::stdio::stderr()
        } else {
            crate::agent_state::stdio::stdout()
        };
        let ok = stream.lock().write_all(bytes).is_ok();
        return ok;
    }
    #[cfg(unix)]
    unsafe {
        let mut written = 0usize;
        while written < bytes.len() {
            let n = libc::write(
                fd,
                bytes[written..].as_ptr() as *const libc::c_void,
                bytes.len() - written,
            );
            if n <= 0 {
                return false;
            }
            written += n as usize;
        }
        true
    }
    #[cfg(not(unix))]
    {
        use std::io::Write;
        let ok = if fd == 2 {
            crate::agent_state::stdio::stderr()
                .lock()
                .write_all(bytes)
                .is_ok()
        } else {
            crate::agent_state::stdio::stdout()
                .lock()
                .write_all(bytes)
                .is_ok()
        };
        ok
    }
}

fn numeric_arg(value: f64, default: i32) -> i32 {
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_number() && value.is_finite() {
        return value as i32;
    }
    default
}

fn write_control_sequence(sequence: String, this: crate::closure::JsThis) -> f64 {
    js_bool(write_all_fd(current_fd(1, this), sequence.as_bytes()))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_cursor_to(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    x: f64,
    y: f64,
    _callback: f64,
) -> f64 {
    let x = numeric_arg(x, 0).max(0);
    let y_js = JSValue::from_bits(y.to_bits());
    let sequence = if y_js.is_undefined() {
        format!("\x1b[{}G", x + 1)
    } else {
        let y = numeric_arg(y, 0).max(0);
        format!("\x1b[{};{}H", y + 1, x + 1)
    };
    write_control_sequence(sequence, this)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_move_cursor(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    dx: f64,
    dy: f64,
    _callback: f64,
) -> f64 {
    let dx = numeric_arg(dx, 0);
    let dy = numeric_arg(dy, 0);
    let mut sequence = String::new();
    if dx < 0 {
        sequence.push_str(&format!("\x1b[{}D", -dx));
    } else if dx > 0 {
        sequence.push_str(&format!("\x1b[{}C", dx));
    }
    if dy < 0 {
        sequence.push_str(&format!("\x1b[{}A", -dy));
    } else if dy > 0 {
        sequence.push_str(&format!("\x1b[{}B", dy));
    }
    write_control_sequence(sequence, this)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_clear_line(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    dir: f64,
    _callback: f64,
) -> f64 {
    let mode = match numeric_arg(dir, 0) {
        -1 => 1,
        1 => 0,
        _ => 2,
    };
    write_control_sequence(format!("\x1b[{}K", mode), this)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_clear_screen_down(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    _callback: f64,
) -> f64 {
    write_control_sequence("\x1b[0J".to_string(), this)
}

fn winsize_value(fd: i32) -> Option<(i32, i32)> {
    winsize_impl(fd).inspect(|(cols, rows)| {
        CACHED_COLS.store(*cols, Ordering::Relaxed);
        CACHED_ROWS.store(*rows, Ordering::Relaxed);
    })
}

/// Node's `WriteStream` size: `columns` and `rows` are the stream's own data
/// properties, set from its fd's window size at construction and by
/// `_refreshSize` (Node's SIGWINCH listener). Reads of a stream value are then
/// ordinary own-key reads that its shape answers; a failed size query leaves
/// the properties as they were, as in Node.
pub(crate) fn refresh_write_stream_size(obj: *mut ObjectHeader, fd: i32) {
    if obj.is_null() {
        return;
    }
    let Some((cols, rows)) = winsize_value(fd) else {
        return;
    };
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::object::js_object_set_field_by_name(obj, named_key(b"columns"), cols as f64);
    crate::object::js_object_set_field_by_name(obj, named_key(b"rows"), rows as f64);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_get_window_size(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let fd = current_fd(1, this);
    let arr = crate::array::js_array_alloc(2);
    let (cols, rows) = winsize_value(fd).unwrap_or((0, 0));
    let col_value = if cols > 0 {
        cols as f64
    } else {
        TAG_UNDEFINED_F64
    };
    let row_value = if rows > 0 {
        rows as f64
    } else {
        TAG_UNDEFINED_F64
    };
    let arr = crate::array::js_array_push_f64(arr, col_value);
    let arr = crate::array::js_array_push_f64(arr, row_value);
    f64::from_bits(JSValue::pointer(arr as *const u8).bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_refresh_size(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let fd = current_fd(1, this);
    match this_object(this) {
        Some(obj) => refresh_write_stream_size(obj, fd),
        None => {
            let _ = winsize_value(fd);
        }
    }
    TAG_UNDEFINED_F64
}

fn register_resize_callback(callback: i64) {
    RESIZE_CALLBACK.with(|cb| *cb.borrow_mut() = Some(callback));
    install_sigwinch();
    if let Some((cols, rows)) = winsize_impl(1) {
        CACHED_COLS.store(cols, Ordering::Relaxed);
        CACHED_ROWS.store(rows, Ordering::Relaxed);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_on(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    if event_name_from_value(event).as_deref() == Some("resize") && this_has_fd(this) {
        let callback = callback_ptr_from_value(callback);
        if callback != 0 {
            register_resize_callback(callback);
        }
    }
    this_value(this)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_remove_listener(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    _callback: f64,
) -> f64 {
    if event_name_from_value(event).as_deref() == Some("resize") && this_has_fd(this) {
        RESIZE_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    }
    this_value(this)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tty_write_stream_remove_all_listeners(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
) -> f64 {
    let event_js = JSValue::from_bits(event.to_bits());
    if (event_js.is_undefined() || event_name_from_value(event).as_deref() == Some("resize"))
        && this_has_fd(this)
    {
        RESIZE_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    }
    this_value(this)
}

pub fn throw_invalid_fd(fd: f64) -> ! {
    let mut rendered = [0u8; 32];
    let len = crate::string::concat::format_number_into(fd, &mut rendered);
    let message = format!(
        "\"fd\" must be a positive integer: {}",
        std::str::from_utf8(&rendered[..len]).unwrap_or_default()
    );
    crate::exception::throw_core(crate::error::CoreError::range_error_with_own_code(
        message.as_bytes(),
        b"ERR_INVALID_FD",
    ))
}

pub fn throw_tty_init_failed() -> ! {
    let message = "TTY initialization failed: uv_tty_init returned EINVAL (invalid argument)";
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "ERR_TTY_INIT_FAILED");
    crate::exception::throw_core(crate::error::CoreError::named(b"SystemError", msg))
}

/// `process.stdin.isTTY` / `process.stdout.isTTY` / `process.stderr.isTTY`.
/// Per Node's docs these are `true` when the stream is a TTY and
/// `undefined` otherwise (intentionally — it's a presence test). This
/// differs from `tty.isatty(fd)`, which always returns a boolean.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdin_isatty() -> f64 {
    if isatty_impl(0) {
        f64::from_bits(0x7FFC_0000_0000_0004) // TAG_TRUE
    } else {
        f64::from_bits(0x7FFC_0000_0000_0001) // TAG_UNDEFINED
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdout_isatty() -> f64 {
    if isatty_impl(1) {
        f64::from_bits(0x7FFC_0000_0000_0004)
    } else {
        f64::from_bits(0x7FFC_0000_0000_0001)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stderr_isatty() -> f64 {
    if isatty_impl(2) {
        f64::from_bits(0x7FFC_0000_0000_0004)
    } else {
        f64::from_bits(0x7FFC_0000_0000_0001)
    }
}

/// `process.stdout.columns` — terminal width in cells, or `undefined`
/// when stdout isn't a TTY.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdout_columns() -> f64 {
    match winsize_impl(1) {
        Some((cols, rows)) => {
            CACHED_COLS.store(cols, Ordering::Relaxed);
            CACHED_ROWS.store(rows, Ordering::Relaxed);
            cols as f64
        }
        None => f64::from_bits(0x7FFC_0000_0000_0001), // TAG_UNDEFINED
    }
}

/// `process.stdout.rows` — terminal height in cells, or `undefined`
/// when stdout isn't a TTY.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdout_rows() -> f64 {
    match winsize_impl(1) {
        Some((cols, rows)) => {
            CACHED_COLS.store(cols, Ordering::Relaxed);
            CACHED_ROWS.store(rows, Ordering::Relaxed);
            rows as f64
        }
        None => f64::from_bits(0x7FFC_0000_0000_0001), // TAG_UNDEFINED
    }
}

/// `process.stdout.on(event, cb)` — currently only handles `'resize'`,
/// which installs SIGWINCH and stashes the callback. Other events are
/// silently ignored (they're not currently supported on stdout).
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdout_on(event_ptr: *const StringHeader, callback: i64) -> f64 {
    process_stdout_on_register(event_ptr, callback);
    crate::os_hook_slots::js_process_stdout()
}

/// The registration half of [`js_process_stdout_on`]: a `resize` callback is
/// stashed (SIGWINCH installed); any other event is ignored. Reads no stream.
pub(crate) fn process_stdout_on_register(event_ptr: *const StringHeader, callback: i64) {
    if event_ptr.is_null() {
        return;
    }
    let event = unsafe {
        let len = (*event_ptr).byte_len as usize;
        let data = (event_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let slice = std::slice::from_raw_parts(data, len);
        std::str::from_utf8(slice).unwrap_or("")
    };
    if event == "resize" {
        register_resize_callback(callback);
    }
}

/// Drain the resize-pending flag and fire the registered resize
/// callback. Called from the event-loop pump on every tick. Returns
/// the number of callbacks fired (0 or 1).
#[unsafe(no_mangle)]
pub extern "C" fn js_tty_resize_drain() -> i32 {
    if !RESIZE_PENDING.swap(false, Ordering::AcqRel) {
        return 0;
    }
    // Refresh the cache before firing — the callback typically reads
    // process.stdout.columns/.rows, and we want it to see the new
    // values, not the pre-resize values.
    if let Some((cols, rows)) = winsize_impl(1) {
        CACHED_COLS.store(cols, Ordering::Relaxed);
        CACHED_ROWS.store(rows, Ordering::Relaxed);
    }
    crate::os_hook_slots::refresh_tty_stream_sizes();
    let cb = RESIZE_CALLBACK.with(|c| *c.borrow());
    if let Some(cb_i64) = cb {
        let closure = cb_i64 as *const ClosureHeader;
        crate::exception::run_host_callback(|| {
            js_closure_call0(closure, crate::closure::plain_call_receiver())
        });
        return 1;
    }
    0
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(all(test, unix))]
#[path = "tty/raw_mode_tests.rs"]
mod raw_mode_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    struct FdGuard(i32);

    #[cfg(unix)]
    impl Drop for FdGuard {
        fn drop(&mut self) {
            unsafe {
                libc::close(self.0);
            }
        }
    }

    #[test]
    fn columns_undefined_when_not_tty() {
        // In test runner stdout is not a TTY → columns/rows return TAG_UNDEFINED.
        let cols = js_process_stdout_columns();
        let rows = js_process_stdout_rows();
        // Both should be TAG_UNDEFINED bits (0x7FFC_0000_0000_0001).
        assert_eq!(cols.to_bits(), 0x7FFC_0000_0000_0001);
        assert_eq!(rows.to_bits(), 0x7FFC_0000_0000_0001);
    }

    /// #13686: a TTY write stream sized by its own `columns`/`rows` keys keeps
    /// `tty.WriteStream.prototype` as its [[Prototype]]: `Object.getPrototypeOf`
    /// and inherited reads of `isTTY` and the stream methods all see it.
    #[test]
    fn sized_write_stream_keeps_write_stream_prototype() {
        ensure_tty_prototypes();
        let _no_move = crate::gc::GcSuppressScope::new();
        let proto = crate::object::class_prototype_object(CLASS_ID_TTY_WRITE_STREAM);
        assert!(!proto.is_null());
        let obj = crate::object::js_object_alloc_class_with_keys(
            CLASS_ID_TTY_WRITE_STREAM,
            0,
            0,
            std::ptr::null(),
            0,
        );
        crate::object::js_object_set_field_by_name(obj, named_key(b"columns"), 80.0);
        crate::object::js_object_set_field_by_name(obj, named_key(b"rows"), 25.0);
        let got = crate::object::js_object_get_prototype_of(ptr_value(obj));
        assert_eq!(got.to_bits(), ptr_value(proto).to_bits());
        let is_tty = crate::object::js_object_get_field_by_name(obj, named_key(b"isTTY"));
        assert_eq!(is_tty.bits(), TAG_TRUE);
        let cursor_to = crate::object::js_object_get_field_by_name(obj, named_key(b"cursorTo"));
        assert!(cursor_to.is_pointer());
    }

    #[test]
    fn resize_drain_with_no_callback_returns_zero() {
        RESIZE_PENDING.store(true, Ordering::Release);
        // No callback registered → drain consumes flag, returns 0.
        assert_eq!(js_tty_resize_drain(), 0);
        // Flag now cleared.
        assert_eq!(js_tty_resize_drain(), 0);
    }

    #[test]
    fn isatty_returns_tag_true_or_false() {
        // Result is always a NaN-boxed bool — TAG_TRUE or TAG_FALSE.
        let v = js_tty_isatty(0.0);
        let bits = v.to_bits();
        assert!(
            bits == 0x7FFC_0000_0000_0003 || bits == 0x7FFC_0000_0000_0004,
            "expected TAG_FALSE or TAG_TRUE, got {:#x}",
            bits
        );
    }

    #[test]
    fn isatty_fd_arg_matches_node_validation() {
        assert_eq!(tty_isatty_fd_arg(0.0), Some(0));
        assert_eq!(tty_isatty_fd_arg(-0.0), Some(0));
        assert_eq!(tty_isatty_fd_arg(i32::MAX as f64), Some(i32::MAX));
        assert_eq!(tty_isatty_fd_arg((i32::MAX as f64) + 1.0), None);
        assert_eq!(tty_isatty_fd_arg(-1.0), None);
        assert_eq!(tty_isatty_fd_arg(1.5), None);
        assert_eq!(tty_isatty_fd_arg(f64::NAN), None);
        assert_eq!(tty_isatty_fd_arg(f64::INFINITY), None);
        assert_eq!(tty_isatty_fd_arg(f64::NEG_INFINITY), None);

        assert_eq!(tty_isatty_fd_arg(f64::from(7)), Some(7));
        assert_eq!(tty_isatty_fd_arg(f64::from(-1)), None);

        assert_eq!(tty_isatty_fd_arg(TAG_TRUE_F64), None);
        assert_eq!(tty_isatty_fd_arg(TAG_FALSE_F64), None);
        assert_eq!(tty_isatty_fd_arg(TAG_UNDEFINED_F64), None);
        assert_eq!(
            tty_isatty_fd_arg(f64::from_bits(crate::value::TAG_NULL)),
            None
        );
        assert_eq!(
            tty_isatty_fd_arg(f64::from_bits(
                JSValue::try_short_string(b"0").unwrap().bits()
            )),
            None
        );
    }

    /// Windows: isatty/columns/rows/setRawMode against std handles that are
    /// guaranteed pipes. `cargo test` doesn't guarantee the harness's own
    /// std handles are redirected (a direct terminal run inherits the
    /// console), so the test re-invokes itself with all three std streams
    /// piped and does the assertions in the child — deterministic whether
    /// or not the environment has a console.
    #[cfg(windows)]
    #[test]
    fn isatty_and_winsize_report_false_for_piped_std_handles() {
        if crate::agent_state::env::std_var_os("PERRY_TTY_TEST_PIPED_CHILD").is_some() {
            // All three std handles are pipes here.
            assert_eq!(js_tty_isatty(0.0).to_bits(), TAG_FALSE_F64.to_bits());
            assert_eq!(js_tty_isatty(1.0).to_bits(), TAG_FALSE_F64.to_bits());
            assert_eq!(js_tty_isatty(2.0).to_bits(), TAG_FALSE_F64.to_bits());
            assert!(!is_tty_fd(0));
            // Node: `.isTTY` is undefined (not false) on non-TTY streams.
            assert_eq!(
                js_process_stdout_isatty().to_bits(),
                TAG_UNDEFINED_F64.to_bits()
            );
            // No console screen buffer → columns/rows undefined.
            assert_eq!(
                js_process_stdout_columns().to_bits(),
                TAG_UNDEFINED_F64.to_bits()
            );
            assert_eq!(
                js_process_stdout_rows().to_bits(),
                TAG_UNDEFINED_F64.to_bits()
            );
            // setRawMode(true) must fail on a piped stdin — and must not
            // have saved anything to restore.
            assert!(!set_fd_raw_mode(0, true));
            return;
        }
        let exe = std::env::current_exe().expect("current_exe");
        let output = std::process::Command::new(exe)
            .args([
                "tty::tests::isatty_and_winsize_report_false_for_piped_std_handles",
                "--exact",
                "--nocapture",
            ])
            .env("PERRY_TTY_TEST_PIPED_CHILD", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .expect("spawn self with piped std handles");
        assert!(
            output.status.success(),
            "piped-child assertions failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(unix)]
    #[test]
    fn write_stream_init_accepts_pipe_fd() {
        let mut fds = [0; 2];
        let rc = unsafe { libc::pipe(fds.as_mut_ptr()) };
        assert_eq!(rc, 0);
        let _read_guard = FdGuard(fds[0]);
        let write_guard = FdGuard(fds[1]);

        assert!(!is_tty_fd(write_guard.0));
        assert!(can_init_write_stream_fd(write_guard.0));
    }

    #[cfg(unix)]
    #[test]
    fn write_stream_init_rejects_regular_file_fd() {
        use std::os::unix::io::AsRawFd;

        let path =
            std::env::temp_dir().join(format!("perry-tty-regular-file-{}", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&path)
            .unwrap();

        assert!(!is_tty_fd(file.as_raw_fd()));
        assert!(!can_init_write_stream_fd(file.as_raw_fd()));

        drop(file);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn color_depth_env_rules_match_node_levels() {
        let depth = |pairs: &[(&str, &str)]| {
            color_depth_from_lookup(|name| {
                pairs
                    .iter()
                    .find_map(|(key, value)| (*key == name).then(|| (*value).to_string()))
            })
        };
        assert_eq!(depth(&[]), 1);
        assert_eq!(depth(&[("FORCE_COLOR", "0")]), 1);
        assert_eq!(depth(&[("FORCE_COLOR", "1")]), 4);
        assert_eq!(depth(&[("FORCE_COLOR", "2")]), 8);
        assert_eq!(depth(&[("FORCE_COLOR", "3")]), 24);
        assert_eq!(depth(&[("TERM", "dumb")]), 1);
        assert_eq!(depth(&[("TERM", "xterm")]), 4);
        assert_eq!(depth(&[("TERM", "xterm-256color")]), 8);
        assert_eq!(depth(&[("COLORTERM", "truecolor")]), 24);
        assert_eq!(depth(&[("TMUX", "1")]), 24);
        assert_eq!(depth(&[("CI", "1"), ("TRAVIS", "1")]), 8);
        assert_eq!(depth(&[("CI", "1"), ("GITHUB_ACTIONS", "true")]), 24);
    }

    #[test]
    fn has_colors_uses_depth_thresholds() {
        assert!(has_colors_for_depth(2.0, 1));
        assert!(!has_colors_for_depth(3.0, 1));
        assert!(has_colors_for_depth(16.0, 4));
        assert!(!has_colors_for_depth(17.0, 4));
        assert!(has_colors_for_depth(256.0, 8));
        assert!(!has_colors_for_depth(257.0, 8));
        assert!(has_colors_for_depth(16_777_216.0, 24));
        assert!(!has_colors_for_depth(16_777_217.0, 24));
    }
}
