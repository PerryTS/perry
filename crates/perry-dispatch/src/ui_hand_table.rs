//! `PERRY_UI_HAND_TABLE`: the perry/ui calls codegen lowers by hand (its
//! `native_ui_*_branch.rs` arms, taken before `PERRY_UI_TABLE` is
//! consulted). Codegen does not lower from these rows; they declare what the
//! hand-written lowering and its runtime entry do with each argument, so
//! every consumer that asks what a perry/ui call does reads one shape
//! (`perry_ui_hand_lookup` before `perry_ui_lookup`).

use super::*;

pub const PERRY_UI_HAND_TABLE: &[MethodRow] = &[
    // onFrame(cb) -> frame id (a POINTER-tagged handle). perry-runtime
    // frame.rs: `js_frame_tick` calls it once per display refresh as
    // `cb(timestampMs, deltaMs)` inside `with_uncaught_trap`.
    MethodRow {
        method: "onFrame",
        runtime: "js_on_frame_callback",
        args: &[ArgKind::Callback(Callback {
            params: &[CbArg::Num, CbArg::Num],
            result: CbResult::Ignored,
            reported: true,
        })],
        ret: ReturnKind::Widget,
    },
    // cancelFrame(id): the id's bits.
    MethodRow {
        method: "cancelFrame",
        runtime: "js_cancel_frame",
        args: &[ArgKind::Widget],
        ret: ReturnKind::Void,
    },
    // App({ title, width, height, body, ... }): codegen reads each key of
    // the literal (`native_ui_appshell_branch.rs`), or of any other config at
    // run time ([[Get]], in this order: `runtime_config.rs`), then runs the
    // app's event loop inside the call.
    MethodRow {
        method: "App",
        runtime: "perry_ui_app_create",
        args: &[ArgKind::Config(&[
            ("title", ArgKind::Str),
            ("width", ArgKind::F64),
            ("height", ArgKind::F64),
            ("body", ArgKind::Widget),
            ("icon", ArgKind::Str),
            ("windowState", ArgKind::Str),
            ("frameAutosaveName", ArgKind::Str),
            ("frameless", ArgKind::F64),
            ("level", ArgKind::Str),
            ("transparent", ArgKind::F64),
            ("vibrancy", ArgKind::Str),
            ("activationPolicy", ArgKind::Str),
            ("quitOnLastWindowClose", ArgKind::F64),
        ])],
        ret: ReturnKind::F64,
    },
    // VStack(spacing, children, style?) / VStack(children, style?), and
    // HStack alike (`native_tui_layout_branch.rs`): the spacing is lowered
    // as a number's bits, the stack is created, each child is added by its
    // handle (`perry_ui_widget_add_child`), then the style literal applies.
    MethodRow {
        method: "VStack",
        runtime: "perry_ui_vstack_create",
        args: &[ArgKind::F64, ArgKind::Widgets, ArgKind::Style],
        ret: ReturnKind::Widget,
    },
    MethodRow {
        method: "HStack",
        runtime: "perry_ui_hstack_create",
        args: &[ArgKind::F64, ArgKind::Widgets, ArgKind::Style],
        ret: ReturnKind::Widget,
    },
    // Image({ url, alt?, systemName? }) / Image(url, alt?)
    // (`native_ui_appshell_branch.rs`): a config object is read key by key,
    // `systemName` creating a symbol image, `url` and `alt` the URL image;
    // the positional form passes both strings' bits. A config that is no
    // literal is read at run time in this order; a string is the URL.
    MethodRow {
        method: "Image",
        runtime: "perry_ui_image_create_url",
        args: &[
            ArgKind::Config(&[
                ("url", ArgKind::Str),
                ("alt", ArgKind::Str),
                ("systemName", ArgKind::Str),
            ]),
            ArgKind::Str,
        ],
        ret: ReturnKind::Widget,
    },
    // Button(label, onPress?, style?) (`native_ui_widgets_branch.rs`): the
    // label's bits, the handler kept and called with no values on a click
    // (`Callback::run`, untrapped; android `callback::invoke0`), then the style
    // literal applies.
    MethodRow {
        method: "Button",
        runtime: "perry_ui_button_create",
        args: &[ArgKind::Str, Callback::with(&[]), ArgKind::Style],
        ret: ReturnKind::Widget,
    },
    // WebView({ url, width?, height?, userAgent?, allowedDomains?, ephemeral?,
    // onShouldNavigate?, onLoaded?, onError? }) (`native_ui_appshell_branch.rs`):
    // codegen reads each key of the literal, or of any other config at run
    // time in this order. Every backend keeps the callbacks
    // in the shared `perry_ui::webview` and calls them from there, untrapped:
    // `allows` asks onShouldNavigate with the URL and reads the answer's bits
    // (`js::accepts`), `loaded` passes the URL, `failed` a code and a message.
    // The domains are read as strings during the call (`js::read_strings`).
    MethodRow {
        method: "WebView",
        runtime: "perry_ui_webview_create",
        args: &[ArgKind::Config(&[
            ("url", ArgKind::Str),
            ("width", ArgKind::F64),
            ("height", ArgKind::F64),
            ("userAgent", ArgKind::Str),
            ("allowedDomains", ArgKind::TextItems),
            ("ephemeral", ArgKind::F64),
            (
                "onShouldNavigate",
                Callback::returning(&[CbArg::Str], CbResult::Bits),
            ),
            ("onLoaded", Callback::with(&[CbArg::Str])),
            ("onError", Callback::with(&[CbArg::Num, CbArg::Str])),
        ])],
        ret: ReturnKind::Widget,
    },
    // showToast(msg): `perry_web_show_toast` / `perry_arkts_show_toast`
    // convert the value with `js_jsvalue_to_string`.
    MethodRow {
        method: "showToast",
        runtime: "perry_arkts_show_toast",
        args: &[ArgKind::Text],
        ret: ReturnKind::Void,
    },
    // setText(id, value): `perry_arkts_set_text` converts both.
    MethodRow {
        method: "setText",
        runtime: "perry_arkts_set_text",
        args: &[ArgKind::Text, ArgKind::Text],
        ret: ReturnKind::Void,
    },
];
