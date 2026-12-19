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
    // the literal (`native_ui_appshell_branch.rs`), then runs the app's
    // event loop inside the call.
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
    // the positional form passes both strings' bits.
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
