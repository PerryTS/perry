//! `NSTextView` only toggles the underline itself: bold and italic are fonts, which the font
//! manager converts.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSRange, NSString};

// NSFontTraitMask
const ITALIC: usize = 1;
const BOLD: usize = 2;

pub fn toggle_bold(handle: i64) {
    toggle(handle, BOLD);
}

pub fn toggle_italic(handle: i64) {
    toggle(handle, ITALIC);
}

pub fn toggle_underline(handle: i64) {
    if let Some(view) = super::text_view(handle) {
        let _: () = unsafe { msg_send![&*view, underline: None::<&AnyObject>] };
    }
}

/// Give the selection `style`, or take it away when its first character has it. Without a
/// selection, change what the user types next.
fn toggle(handle: i64, style: usize) {
    let Some(view) = super::text_view(handle) else {
        return;
    };
    let key = NSString::from_str("NSFont");
    unsafe {
        let selected: NSRange = msg_send![&*view, selectedRange];
        let storage: Retained<AnyObject> = msg_send![&*view, textStorage];
        if selected.length == 0 {
            let typing: Retained<AnyObject> = msg_send![&*view, typingAttributes];
            let typing: Retained<AnyObject> = msg_send![&*typing, mutableCopy];
            let font: Option<Retained<AnyObject>> = msg_send![&*typing, objectForKey: &*key];
            let font = with_style(font, style, None);
            let _: () = msg_send![&*typing, setObject: &*font, forKey: &*key];
            let _: () = msg_send![&*view, setTypingAttributes: &*typing];
            return;
        }
        let allowed: bool = msg_send![
            &*view,
            shouldChangeTextInRange: selected,
            replacementString: None::<&NSString>
        ];
        if !allowed {
            return;
        }
        let _: () = msg_send![&*storage, beginEditing];
        let end = selected.location + selected.length;
        let mut at = selected.location;
        let mut add = None;
        while at < end {
            let mut run = NSRange::new(0, 0);
            let font: Option<Retained<AnyObject>> = msg_send![
                &*storage,
                attribute: &*key,
                atIndex: at,
                longestEffectiveRange: &mut run,
                inRange: NSRange::new(at, end - at)
            ];
            let add = *add.get_or_insert_with(|| !has_style(font.as_deref(), style));
            let font = with_style(font, style, Some(add));
            let _: () = msg_send![&*storage, addAttribute: &*key, value: &*font, range: run];
            at = run.location + run.length;
        }
        let _: () = msg_send![&*storage, endEditing];
        let _: () = msg_send![&*view, didChangeText];
    }
}

fn manager() -> Retained<AnyObject> {
    unsafe { msg_send![class!(NSFontManager), sharedFontManager] }
}

fn has_style(font: Option<&AnyObject>, style: usize) -> bool {
    font.is_some_and(|font| {
        let traits: usize = unsafe { msg_send![&*manager(), traitsOfFont: font] };
        traits & style != 0
    })
}

/// `font`, or the one text has by default, with `style` or without it. `None` toggles it.
fn with_style(
    font: Option<Retained<AnyObject>>,
    style: usize,
    add: Option<bool>,
) -> Retained<AnyObject> {
    // Text without a font is drawn in Helvetica 12.
    let font =
        font.unwrap_or_else(|| unsafe { msg_send![class!(NSFont), userFontOfSize: 12.0f64] });
    if add.unwrap_or_else(|| !has_style(Some(&font), style)) {
        unsafe { msg_send![&*manager(), convertFont: &*font, toHaveTrait: style] }
    } else {
        unsafe { msg_send![&*manager(), convertFont: &*font, toNotHaveTrait: style] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_toggles_on_and_off() {
        for style in [BOLD, ITALIC] {
            let on = with_style(None, style, None);
            assert!(has_style(Some(&on), style));
            let both = with_style(Some(on.clone()), BOLD | ITALIC, Some(true));
            assert!(has_style(Some(&both), BOLD) && has_style(Some(&both), ITALIC));
            assert!(!has_style(Some(&with_style(Some(on), style, None)), style));
        }
    }
}
