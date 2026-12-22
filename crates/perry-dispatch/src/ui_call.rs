//! How a call lines up with its row. A row's `args` are the runtime ABI,
//! which is wider than some call forms: codegen fills an ABI slot the call
//! does not pass with a fixed value, lets a trailing optional string or
//! number default, or takes one extra trailing argument of a
//! widget-returning row as an inline style. [`ui_call_shape`] is that
//! alignment; codegen lowers by it, and an analysis that reads a call by its
//! row reads each argument by the kind of the slot it fills.

use super::*;

/// What fills one ABI slot of a row.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UiSlot {
    /// The call's argument `i`.
    Arg(usize),
    /// A fixed number: an app handle the runtime ignores, a default offset,
    /// a source origin, or `-1` for an image's intrinsic size.
    Num(i64),
    /// The empty string: an omitted trailing optional string.
    EmptyStr,
}

/// A call's alignment with its row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiCall {
    /// One per ABI slot, in the row's order. A slot may repeat an argument
    /// (`setPadding(w, v)` fans `v` out to four edges); codegen evaluates it
    /// once.
    pub slots: Vec<UiSlot>,
    /// The argument codegen reads as an inline style literal after the
    /// widget is created (`apply_inline_style`).
    pub style: Option<usize>,
}

impl UiCall {
    /// The kind of the call's argument `i`: the kind of the first slot it
    /// fills, `Style` for the inline style, `None` for an argument codegen
    /// does not lower.
    pub fn arg_kind(&self, row: &MethodRow, i: usize) -> Option<ArgKind> {
        if self.style == Some(i) {
            return Some(ArgKind::Style);
        }
        self.slots
            .iter()
            .position(|s| *s == UiSlot::Arg(i))
            .map(|j| row.args[j])
    }

    /// Some argument fills more than one slot.
    pub fn fans_out(&self) -> bool {
        self.slots
            .iter()
            .enumerate()
            .any(|(j, s)| matches!(s, UiSlot::Arg(_)) && self.slots[..j].contains(s))
    }
}

/// How a call of `row` with `argc` arguments fills the row's ABI slots
/// (`recv`: an instance method, its receiver not counted). `None`: no
/// alignment exists, the call is a compile error (free calls) or passes the
/// arguments it has (instance calls).
pub fn ui_call_shape(row: &MethodRow, argc: usize, recv: bool) -> Option<UiCall> {
    let n = row.args.len();
    let arg = UiSlot::Arg;
    let plain = |argc: usize| UiCall {
        slots: (0..argc).map(arg).collect(),
        style: None,
    };
    let slots = |slots: Vec<UiSlot>| Some(UiCall { slots, style: None });
    // `setPadding(w, v)` / `w.setPadding(v)`: one value for the four edges.
    if row.method == "setPadding" {
        match (recv, argc, n) {
            (false, 2, 5) => return slots(vec![arg(0), arg(1), arg(1), arg(1), arg(1)]),
            (true, 1, 4) => return slots(vec![arg(0); 4]),
            _ => {}
        }
    }
    // `drawImage(image, dx, dy[, dw, dh])`: the source rectangle is the
    // whole image, a missing size the image's own.
    if row.method == "drawImage" && n == 9 {
        let whole = [
            arg(0),
            UiSlot::Num(0),
            UiSlot::Num(0),
            UiSlot::Num(-1),
            UiSlot::Num(-1),
        ];
        return match argc {
            3 => slots(
                [
                    &whole[..],
                    &[arg(1), arg(2), UiSlot::Num(-1), UiSlot::Num(-1)],
                ]
                .concat(),
            ),
            5 => slots([&whole[..], &[arg(1), arg(2), arg(3), arg(4)]].concat()),
            _ if recv => Some(plain(argc.min(n))),
            _ => (argc == n).then(|| plain(n)),
        };
    }
    if recv {
        return Some(plain(argc.min(n)));
    }
    // `appSetTimer(intervalMs, cb)` / `appSetActivationPolicy(policy)`: the
    // app handle the runtime ignores is not passed.
    if matches!(row.method, "appSetTimer" | "appSetActivationPolicy")
        && argc + 1 == n
        && row.args[0] == ArgKind::Widget
    {
        return slots(
            std::iter::once(UiSlot::Num(0))
                .chain((0..argc).map(arg))
                .collect(),
        );
    }
    // `scrollviewSetOffset(view, y)`, the form that predates `x`.
    if row.runtime == "perry_ui_scrollview_set_offset" && argc == 2 && n == 3 {
        return slots(vec![arg(0), UiSlot::Num(0), arg(1)]);
    }
    // Omitted trailing optional strings and numbers.
    if argc < n
        && row.args[argc..]
            .iter()
            .all(|k| matches!(k, ArgKind::Str | ArgKind::F64))
    {
        return slots(
            (0..argc)
                .map(arg)
                .chain(row.args[argc..].iter().map(|k| match k {
                    ArgKind::Str => UiSlot::EmptyStr,
                    _ => UiSlot::Num(0),
                }))
                .collect(),
        );
    }
    if argc == n {
        return Some(plain(n));
    }
    // One extra trailing argument of a widget constructor: an inline style.
    if argc == n + 1 && row.ret == ReturnKind::Widget {
        return Some(UiCall {
            slots: (0..n).map(arg).collect(),
            style: Some(n),
        });
    }
    None
}
