//! `NSUserDefaults`: the preferences of the program and the store of its app group.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use perry_ui::storage::Preference;

pub(super) type Defaults = Retained<AnyObject>;

pub(super) fn standard() -> Defaults {
    unsafe { msg_send![class!(NSUserDefaults), standardUserDefaults] }
}

pub(super) fn of_suite(name: &str) -> Option<Defaults> {
    let name = NSString::from_str(name);
    unsafe {
        let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), alloc];
        let defaults: *mut AnyObject = msg_send![defaults, initWithSuiteName: &*name];
        Retained::from_raw(defaults)
    }
}

pub(super) fn set(defaults: &Defaults, key: &str, value: Preference) {
    let key = NSString::from_str(key);
    unsafe {
        match value {
            Preference::Text(text) => {
                let text = NSString::from_str(&text);
                let _: () = msg_send![defaults, setObject: &*text, forKey: &*key];
            }
            Preference::Number(number) => {
                let _: () = msg_send![defaults, setDouble: number, forKey: &*key];
            }
        }
    }
}

/// An array gives its first string: `AppleLanguages` is one.
pub(super) fn get(defaults: &Defaults, key: &str) -> Option<Preference> {
    let key = NSString::from_str(key);
    unsafe {
        let value: Option<Retained<AnyObject>> = msg_send![defaults, objectForKey: &*key];
        let value = value?;
        let is = |value: &AnyObject, class: &AnyClass| -> bool {
            msg_send![value, isKindOfClass: class]
        };
        if is(&value, class!(NSNumber)) {
            return Some(Preference::Number(msg_send![&*value, doubleValue]));
        }
        let value = if is(&value, class!(NSArray)) {
            let first: Option<Retained<AnyObject>> = msg_send![&*value, firstObject];
            first?
        } else {
            value
        };
        if !is(&value, class!(NSString)) {
            return None;
        }
        let text = &*(Retained::as_ptr(&value) as *const NSString);
        Some(Preference::Text(text.to_string()))
    }
}

/// Make the changes visible to the other programs of the suite before this one can exit.
pub(super) fn publish(defaults: &Defaults) {
    let _: bool = unsafe { msg_send![defaults, synchronize] };
}

pub(super) fn remove(defaults: &Defaults, key: &str) {
    let key = NSString::from_str(key);
    let _: () = unsafe { msg_send![defaults, removeObjectForKey: &*key] };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suite_keeps_the_type_of_each_value() {
        let suite = of_suite("perry-ui-apple-tests").unwrap();
        let values = [
            Preference::Text("5".into()),
            Preference::Number(1_797_000_000_123.5),
        ];
        for value in values {
            set(&suite, "key", value.clone());
            assert_eq!(get(&suite, "key"), Some(value));
        }
        remove(&suite, "key");
        assert_eq!(get(&suite, "key"), None);
        assert!(matches!(
            get(&standard(), "AppleLanguages"),
            Some(Preference::Text(_))
        ));
    }
}
