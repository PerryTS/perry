use jni::ids::JMethodID;
use jni::objects::{JClass, JObject};
use jni::refs::{Global, Reference};
use jni::signature::RuntimeMethodSignature;
use jni::strings::JNIString;
use jni::{AttachConfig, AttachmentExceptionPolicy, Env, EnvUnowned, JavaVM};
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

/// A shared, type-erased global object reference.
///
/// `jni` 0.21's `GlobalRef` used an internal `Arc`, so cloning it shared one
/// JNI global reference. `jni` 0.22's `Global<T>` is no longer cloneable; the
/// outer `Arc` retains the previous ownership and deletion semantics.
pub type GlobalRef = Arc<Global<JObject<'static>>>;

type ClassGlobal = Global<JClass<'static>>;

/// The global JavaVM reference, set once during JNI_OnLoad.
static JAVA_VM: OnceLock<JavaVM> = OnceLock::new();

/// Cached JNI class and method references (thread-local because JNIEnv is per-thread).
/// These are populated lazily on first use per thread.
pub struct JniCache {
    // --- Classes ---
    pub text_view_class: ClassGlobal,
    pub button_class: ClassGlobal,
    pub linear_layout_class: ClassGlobal,
    pub scroll_view_class: ClassGlobal,
    pub edit_text_class: ClassGlobal,
    pub switch_class: ClassGlobal,
    pub seek_bar_class: ClassGlobal,
    pub space_class: ClassGlobal,
    pub view_class: ClassGlobal,
    pub color_class: ClassGlobal,
    pub typeface_class: ClassGlobal,
    pub popup_menu_class: ClassGlobal,
    pub clipboard_manager_class: ClassGlobal,
    pub context_class: ClassGlobal,
    pub frame_layout_class: ClassGlobal,
    pub view_group_class: ClassGlobal,
    pub view_group_layout_params_class: ClassGlobal,
    pub linear_layout_params_class: ClassGlobal,
    pub frame_layout_params_class: ClassGlobal,
    pub text_watcher_class: ClassGlobal,
    pub perry_bridge_class: ClassGlobal,

    // --- Constructor IDs ---
    pub text_view_init: JMethodID,
    pub button_init: JMethodID,
    pub linear_layout_init: JMethodID,
    pub scroll_view_init: JMethodID,
    pub edit_text_init: JMethodID,
    pub switch_init: JMethodID,
    pub seek_bar_init: JMethodID,
    pub space_init: JMethodID,
    pub view_init: JMethodID,
    pub popup_menu_init: JMethodID,
    pub linear_layout_params_init: JMethodID,
    pub frame_layout_params_init: JMethodID,

    // --- TextView methods ---
    pub text_view_set_text: JMethodID,
    pub text_view_set_text_color: JMethodID,
    pub text_view_set_text_size: JMethodID,
    pub text_view_set_typeface: JMethodID,
    pub text_view_set_text_is_selectable: JMethodID,
    pub text_view_get_text: JMethodID,

    // --- Button methods ---
    pub button_set_text: JMethodID,

    // --- View methods ---
    pub view_set_visibility: JMethodID,
    pub view_set_background_color: JMethodID,
    pub view_set_layout_params: JMethodID,
    pub view_set_padding: JMethodID,
    pub view_set_on_long_click_listener: JMethodID,
    pub view_request_focus: JMethodID,

    // --- ViewGroup methods ---
    pub view_group_add_view: JMethodID,
    pub view_group_add_view_at: JMethodID,
    pub view_group_remove_all_views: JMethodID,
    pub view_group_get_child_count: JMethodID,

    // --- LinearLayout methods ---
    pub linear_layout_set_orientation: JMethodID,

    // --- ScrollView methods ---
    pub scroll_view_add_view: JMethodID,
    pub scroll_view_scroll_to: JMethodID,
    pub scroll_view_get_scroll_y: JMethodID,
    pub scroll_view_smooth_scroll_to: JMethodID,

    // --- EditText methods ---
    pub edit_text_set_hint: JMethodID,
    pub edit_text_set_text: JMethodID,

    // --- SeekBar methods ---
    pub seek_bar_set_max: JMethodID,
    pub seek_bar_set_progress: JMethodID,
    pub seek_bar_get_progress: JMethodID,

    // --- Switch methods ---
    pub switch_set_checked: JMethodID,
    pub switch_is_checked: JMethodID,
    pub switch_set_text: JMethodID,

    // --- Color methods ---
    pub color_argb: JMethodID,

    // --- Typeface methods ---
    pub typeface_create: JMethodID,

    // --- PopupMenu methods ---
    pub popup_menu_get_menu: JMethodID,
    pub popup_menu_show: JMethodID,

    // --- PerryBridge methods ---
    pub perry_bridge_get_activity: JMethodID,
    pub perry_bridge_run_on_ui_thread: JMethodID,

    // --- dp conversion ---
    pub perry_bridge_dp_to_px: JMethodID,
}

thread_local! {
    static JNI_CACHE: RefCell<Option<JniCache>> = const { RefCell::new(None) };
}

/// Initialize the global JavaVM reference. Called from JNI_OnLoad.
pub fn init_vm(vm: JavaVM) {
    let _ = JAVA_VM.set(vm);
}

/// Ensure the global JavaVM is cached, deriving it from a live `Env` when
/// Perry's own `JNI_OnLoad` never ran.
///
/// This happens when the final `.so` also links a native library that defines
/// its own `JNI_OnLoad` (a Bloom-engine game is the canonical case). ELF allows
/// only one `JNI_OnLoad` symbol, and `-Wl,--allow-multiple-definition` keeps
/// whichever the linker saw first — which may be the third-party library's, not
/// Perry's. Perry's JNI entry points are bound by direct export name (the
/// `Java_com_perry_app_PerryBridge_*` `#[unsafe(no_mangle)]` fns), not via
/// `RegisterNatives`, so they still resolve regardless. But the JavaVM cache
/// that `JNI_OnLoad` would have populated gets skipped. Calling this from
/// `nativeInit` (which always runs, on a thread with a valid env) recovers it.
pub fn ensure_vm(env: &Env) {
    if JAVA_VM.get().is_some() {
        return;
    }
    if let Ok(vm) = env.get_java_vm() {
        let _ = JAVA_VM.set(vm);
    }
}

/// Run with the JNI environment for the current thread.
///
/// The 0.21 code permanently attached threads and returned a `JNIEnv` without
/// pushing a local frame or changing pending-exception handling. Use the 0.22
/// closure API with matching attachment settings so all existing explicit
/// local-frame boundaries remain authoritative.
pub fn with_env<R>(f: impl for<'local> FnOnce(&mut Env<'local>) -> R) -> R {
    try_with_env(f).expect("Failed to attach JNI thread")
}

/// Fallible form of [`with_env`] for call sites that previously handled an
/// attachment failure explicitly.
pub fn try_with_env<R>(
    f: impl for<'local> FnOnce(&mut Env<'local>) -> R,
) -> jni::errors::Result<R> {
    let vm = JAVA_VM.get().expect("JavaVM not initialized");
    vm.attach_current_thread_with_config(
        || AttachConfig::new().exceptions_policy(AttachmentExceptionPolicy::Ignore),
        None,
        |env| Ok::<R, jni::errors::Error>(f(env)),
    )
}

/// Upgrade the FFI-safe environment passed to a native method without adding
/// a frame, catching exceptions, or changing the previous panic behavior.
pub fn with_unowned_env<'local, R>(
    env: &mut EnvUnowned<'local>,
    f: impl FnOnce(&mut Env<'local>) -> R,
) -> R {
    match env
        .with_env_no_catch(|env| Ok::<R, jni::errors::Error>(f(env)))
        .into_outcome()
    {
        jni::Outcome::Ok(value) => value,
        // `with_env_no_catch` only forwards the closure's result, and the
        // closure above cannot return `Err` or synthesize `Outcome::Panic`.
        jni::Outcome::Err(error) => unreachable!("infallible JNI closure failed: {error}"),
        jni::Outcome::Panic(payload) => std::panic::resume_unwind(payload),
    }
}

/// Get the JavaVM.
pub fn get_vm() -> &'static JavaVM {
    JAVA_VM.get().expect("JavaVM not initialized")
}

/// Create a shared, type-erased global reference with the same clone semantics
/// as `jni` 0.21's `GlobalRef`.
pub fn new_global_ref<'local, O>(env: &Env, obj: O) -> jni::errors::Result<GlobalRef>
where
    O: Reference + AsRef<JObject<'local>>,
{
    let obj: &JObject<'local> = obj.as_ref();
    env.new_global_ref(obj).map(Arc::new)
}

/// Compatibility binding for the explicit frame management used throughout
/// this crate. `jni` 0.22 made the direct methods private in favor of scoped
/// closures, but changing the lexical scope of these frames would change which
/// local references they release.
pub fn push_local_frame(env: &Env, capacity: i32) -> jni::errors::Result<()> {
    let raw = env.get_raw();
    // SAFETY: `raw` belongs to the live `Env`, and `PushLocalFrame` is valid
    // for every JNI version supported by jni-rs.
    let result = unsafe { ((**raw).v1_2.PushLocalFrame)(raw, capacity) };
    jni::errors::jni_error_code_to_result(result)
}

/// Pop the current explicit local frame, optionally promoting `result` into
/// its parent frame.
///
/// # Safety
///
/// As with `jni` 0.21's `JNIEnv::pop_local_frame`, callers must not use any
/// local reference allocated since the matching `push_local_frame` afterward.
pub unsafe fn pop_local_frame<'local>(
    env: &Env<'local>,
    result: &JObject,
) -> jni::errors::Result<JObject<'local>> {
    let raw = env.get_raw();
    // SAFETY: the caller guarantees frame pairing and reference validity; the
    // returned reference is promoted into the frame represented by `env`.
    let promoted = unsafe { ((**raw).v1_2.PopLocalFrame)(raw, result.as_raw()) };
    // SAFETY: JNI returns either null or a valid local in the parent frame.
    Ok(unsafe { JObject::from_raw(env, promoted) })
}

/// Run `work` in a local frame of its own. A pending exception aborts the next JNI call, so none
/// remains after it.
pub fn in_frame<R>(
    capacity: i32,
    work: impl FnOnce(&mut Env) -> jni::errors::Result<R>,
) -> Option<R> {
    with_env(|env| {
        let framed = push_local_frame(env, capacity).is_ok();
        let result = if framed { work(env).ok() } else { None };
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        if framed {
            unsafe {
                let _ = pop_local_frame(env, &JObject::null());
            }
        }
        result
    })
}

/// Call a method for its effect: `call!(env, object, "name", "(signature)", arguments...)`.
macro_rules! call {
    ($env:expr, $object:expr, $name:literal, $signature:literal $(, $argument:expr)*) => {
        $env.call_method(
            $object,
            jni::jni_str!($name),
            jni::jni_sig!($signature),
            &[$($argument),*],
        )?
    };
}
pub(crate) use call;

/// `extern "C"` accessor used by external `perry.nativeLibrary`
/// crates that need to make JNI calls back into the host app
/// (`@perryts/google-auth`, future Android bindings). Returns
/// the raw `*mut JavaVM` cached from `JNI_OnLoad`, or null if
/// the host hasn't initialized yet. External crates declare this
/// as a weak extern and gracefully resolve their FFI promises
/// with a `jvm-unavailable` slug when null comes back, so a
/// standalone unit-test build that doesn't link perry-ui-android
/// still resolves cleanly. Issue #1138.
#[unsafe(no_mangle)]
pub extern "C" fn perry_android_jvm() -> *mut jni::sys::JavaVM {
    match JAVA_VM.get() {
        Some(vm) => vm.get_raw(),
        None => std::ptr::null_mut(),
    }
}

/// Initialize the JNI class/method cache for the current thread.
/// Must be called after JavaVM is set and from a thread with a valid Env.
pub fn init_cache(env: &mut Env) {
    JNI_CACHE.with(|cache| {
        if cache.borrow().is_some() {
            return;
        }

        let c = build_cache(env);
        *cache.borrow_mut() = Some(c);
    });
}

/// Access the cached JNI references. Lazily initializes the cache if not yet built
/// on the current thread (e.g., when called from the UI thread after nativeInit).
pub fn with_cache<F, R>(f: F) -> R
where
    F: FnOnce(&JniCache) -> R,
{
    JNI_CACHE.with(|cache| {
        // Lazy-init: build cache on first access per thread
        let needs_init = cache.borrow().is_none();
        if needs_init {
            let c = with_env(build_cache);
            *cache.borrow_mut() = Some(c);
        }
        let borrow = cache.borrow();
        let c = borrow.as_ref().unwrap();
        f(c)
    })
}

fn find_class(env: &mut Env, name: &str) -> ClassGlobal {
    let class = env
        .find_class(JNIString::new(name))
        .unwrap_or_else(|_| panic!("Failed to find class: {}", name));
    env.new_global_ref(class)
        .unwrap_or_else(|_| panic!("Failed to create global ref for: {}", name))
}

fn get_method(env: &mut Env, class: &ClassGlobal, name: &str, sig: &str) -> JMethodID {
    let jni_name = JNIString::new(name);
    let parsed_sig = RuntimeMethodSignature::from_str(sig)
        .unwrap_or_else(|_| panic!("Invalid method signature: {sig}"));
    env.get_method_id(class, jni_name, parsed_sig.method_signature())
        .unwrap_or_else(|_| panic!("Failed to find method: {}::{} {}", "<class>", name, sig))
}

fn get_static_method(env: &mut Env, class: &ClassGlobal, name: &str, sig: &str) -> JMethodID {
    let jni_name = JNIString::new(name);
    let parsed_sig = RuntimeMethodSignature::from_str(sig)
        .unwrap_or_else(|_| panic!("Invalid method signature: {sig}"));
    // Static method IDs are the same type as instance method IDs in jni-rs
    let mid = env
        .get_static_method_id(class, jni_name, parsed_sig.method_signature())
        .unwrap_or_else(|_| {
            panic!(
                "Failed to find static method: {}::{} {}",
                "<class>", name, sig
            )
        });
    // Cast — JStaticMethodID and JMethodID are both wrappers around jmethodID
    unsafe { std::mem::transmute(mid) }
}

fn build_cache(env: &mut Env) -> JniCache {
    // Find all classes
    let text_view_class = find_class(env, "android/widget/TextView");
    let button_class = find_class(env, "android/widget/Button");
    let linear_layout_class = find_class(env, "android/widget/LinearLayout");
    let scroll_view_class = find_class(env, "android/widget/ScrollView");
    let edit_text_class = find_class(env, "android/widget/EditText");
    let switch_class = find_class(env, "android/widget/Switch");
    let seek_bar_class = find_class(env, "android/widget/SeekBar");
    let space_class = find_class(env, "android/widget/Space");
    let view_class = find_class(env, "android/view/View");
    let color_class = find_class(env, "android/graphics/Color");
    let typeface_class = find_class(env, "android/graphics/Typeface");
    let popup_menu_class = find_class(env, "android/widget/PopupMenu");
    let clipboard_manager_class = find_class(env, "android/content/ClipboardManager");
    let context_class = find_class(env, "android/content/Context");
    let frame_layout_class = find_class(env, "android/widget/FrameLayout");
    let view_group_class = find_class(env, "android/view/ViewGroup");
    let view_group_layout_params_class = find_class(env, "android/view/ViewGroup$LayoutParams");
    let linear_layout_params_class = find_class(env, "android/widget/LinearLayout$LayoutParams");
    let frame_layout_params_class = find_class(env, "android/widget/FrameLayout$LayoutParams");
    let text_watcher_class = find_class(env, "android/text/TextWatcher");
    let perry_bridge_class = find_class(env, "com/perry/app/PerryBridge");

    // Constructor IDs — all View subclass constructors take (Context)
    let text_view_init = get_method(
        env,
        &text_view_class,
        "<init>",
        "(Landroid/content/Context;)V",
    );
    let button_init = get_method(env, &button_class, "<init>", "(Landroid/content/Context;)V");
    let linear_layout_init = get_method(
        env,
        &linear_layout_class,
        "<init>",
        "(Landroid/content/Context;)V",
    );
    let scroll_view_init = get_method(
        env,
        &scroll_view_class,
        "<init>",
        "(Landroid/content/Context;)V",
    );
    let edit_text_init = get_method(
        env,
        &edit_text_class,
        "<init>",
        "(Landroid/content/Context;)V",
    );
    let switch_init = get_method(env, &switch_class, "<init>", "(Landroid/content/Context;)V");
    let seek_bar_init = get_method(
        env,
        &seek_bar_class,
        "<init>",
        "(Landroid/content/Context;)V",
    );
    let space_init = get_method(env, &space_class, "<init>", "(Landroid/content/Context;)V");
    let view_init = get_method(env, &view_class, "<init>", "(Landroid/content/Context;)V");
    let popup_menu_init = get_method(
        env,
        &popup_menu_class,
        "<init>",
        "(Landroid/content/Context;Landroid/view/View;)V",
    );
    let linear_layout_params_init = get_method(env, &linear_layout_params_class, "<init>", "(II)V");
    let frame_layout_params_init = get_method(env, &frame_layout_params_class, "<init>", "(II)V");

    // TextView methods
    let text_view_set_text = get_method(
        env,
        &text_view_class,
        "setText",
        "(Ljava/lang/CharSequence;)V",
    );
    let text_view_set_text_color = get_method(env, &text_view_class, "setTextColor", "(I)V");
    let text_view_set_text_size = get_method(env, &text_view_class, "setTextSize", "(IF)V");
    let text_view_set_typeface = get_method(
        env,
        &text_view_class,
        "setTypeface",
        "(Landroid/graphics/Typeface;I)V",
    );
    let text_view_set_text_is_selectable =
        get_method(env, &text_view_class, "setTextIsSelectable", "(Z)V");
    let text_view_get_text = get_method(
        env,
        &text_view_class,
        "getText",
        "()Ljava/lang/CharSequence;",
    );

    // Button methods (inherits from TextView)
    let button_set_text = get_method(env, &button_class, "setText", "(Ljava/lang/CharSequence;)V");

    // View methods
    let view_set_visibility = get_method(env, &view_class, "setVisibility", "(I)V");
    let view_set_background_color = get_method(env, &view_class, "setBackgroundColor", "(I)V");
    let view_set_layout_params = get_method(
        env,
        &view_class,
        "setLayoutParams",
        "(Landroid/view/ViewGroup$LayoutParams;)V",
    );
    let view_set_padding = get_method(env, &view_class, "setPadding", "(IIII)V");
    let view_set_on_long_click_listener = get_method(
        env,
        &view_class,
        "setOnLongClickListener",
        "(Landroid/view/View$OnLongClickListener;)V",
    );
    let view_request_focus = get_method(env, &view_class, "requestFocus", "()Z");

    // ViewGroup methods
    let view_group_add_view =
        get_method(env, &view_group_class, "addView", "(Landroid/view/View;)V");
    let view_group_add_view_at =
        get_method(env, &view_group_class, "addView", "(Landroid/view/View;I)V");
    let view_group_remove_all_views = get_method(env, &view_group_class, "removeAllViews", "()V");
    let view_group_get_child_count = get_method(env, &view_group_class, "getChildCount", "()I");

    // LinearLayout methods
    let linear_layout_set_orientation =
        get_method(env, &linear_layout_class, "setOrientation", "(I)V");

    // ScrollView methods
    let scroll_view_add_view =
        get_method(env, &scroll_view_class, "addView", "(Landroid/view/View;)V");
    let scroll_view_scroll_to = get_method(env, &scroll_view_class, "scrollTo", "(II)V");
    let scroll_view_get_scroll_y = get_method(env, &scroll_view_class, "getScrollY", "()I");
    let scroll_view_smooth_scroll_to =
        get_method(env, &scroll_view_class, "smoothScrollTo", "(II)V");

    // EditText methods
    let edit_text_set_hint = get_method(
        env,
        &edit_text_class,
        "setHint",
        "(Ljava/lang/CharSequence;)V",
    );
    let edit_text_set_text = get_method(
        env,
        &edit_text_class,
        "setText",
        "(Ljava/lang/CharSequence;)V",
    );

    // SeekBar methods
    let seek_bar_set_max = get_method(env, &seek_bar_class, "setMax", "(I)V");
    let seek_bar_set_progress = get_method(env, &seek_bar_class, "setProgress", "(I)V");
    let seek_bar_get_progress = get_method(env, &seek_bar_class, "getProgress", "()I");

    // Switch methods
    let switch_set_checked = get_method(env, &switch_class, "setChecked", "(Z)V");
    let switch_is_checked = get_method(env, &switch_class, "isChecked", "()Z");
    let switch_set_text = get_method(env, &switch_class, "setText", "(Ljava/lang/CharSequence;)V");

    // Color static methods
    let color_argb = get_static_method(env, &color_class, "argb", "(IIII)I");

    // Typeface static methods
    let typeface_create = get_static_method(
        env,
        &typeface_class,
        "create",
        "(Ljava/lang/String;I)Landroid/graphics/Typeface;",
    );

    // PopupMenu methods
    let popup_menu_get_menu =
        get_method(env, &popup_menu_class, "getMenu", "()Landroid/view/Menu;");
    let popup_menu_show = get_method(env, &popup_menu_class, "show", "()V");

    // PerryBridge static methods
    let perry_bridge_get_activity = get_static_method(
        env,
        &perry_bridge_class,
        "getActivity",
        "()Landroid/app/Activity;",
    );
    let perry_bridge_run_on_ui_thread =
        get_static_method(env, &perry_bridge_class, "runOnUiThreadBlocking", "(J)V");
    let perry_bridge_dp_to_px = get_static_method(env, &perry_bridge_class, "dpToPx", "(F)I");

    JniCache {
        text_view_class,
        button_class,
        linear_layout_class,
        scroll_view_class,
        edit_text_class,
        switch_class,
        seek_bar_class,
        space_class,
        view_class,
        color_class,
        typeface_class,
        popup_menu_class,
        clipboard_manager_class,
        context_class,
        frame_layout_class,
        view_group_class,
        view_group_layout_params_class,
        linear_layout_params_class,
        frame_layout_params_class,
        text_watcher_class,
        perry_bridge_class,

        text_view_init,
        button_init,
        linear_layout_init,
        scroll_view_init,
        edit_text_init,
        switch_init,
        seek_bar_init,
        space_init,
        view_init,
        popup_menu_init,
        linear_layout_params_init,
        frame_layout_params_init,

        text_view_set_text,
        text_view_set_text_color,
        text_view_set_text_size,
        text_view_set_typeface,
        text_view_set_text_is_selectable,
        text_view_get_text,
        button_set_text,
        view_set_visibility,
        view_set_background_color,
        view_set_layout_params,
        view_set_padding,
        view_set_on_long_click_listener,
        view_request_focus,
        view_group_add_view,
        view_group_add_view_at,
        view_group_remove_all_views,
        view_group_get_child_count,
        linear_layout_set_orientation,
        scroll_view_add_view,
        scroll_view_scroll_to,
        scroll_view_get_scroll_y,
        scroll_view_smooth_scroll_to,
        edit_text_set_hint,
        edit_text_set_text,
        seek_bar_set_max,
        seek_bar_set_progress,
        seek_bar_get_progress,
        switch_set_checked,
        switch_is_checked,
        switch_set_text,
        color_argb,
        typeface_create,
        popup_menu_get_menu,
        popup_menu_show,
        perry_bridge_get_activity,
        perry_bridge_run_on_ui_thread,
        perry_bridge_dp_to_px,
    }
}
