//! The language of the user.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

fn language() -> Option<String> {
    let code: Option<Retained<NSString>> = unsafe {
        let locale: Retained<AnyObject> = msg_send![class!(NSLocale), currentLocale];
        msg_send![&*locale, languageCode]
    };
    perry_ui::locale::language(&code?.to_string())
}

perry_ui::export_locale!(language);
