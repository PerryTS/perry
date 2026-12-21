//! Secrets, as generic passwords of the service `perry`.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use std::ffi::c_void;

unsafe extern "C" {
    fn SecItemAdd(attributes: *const AnyObject, result: *mut *mut AnyObject) -> i32;
    fn SecItemCopyMatching(query: *const AnyObject, result: *mut *mut AnyObject) -> i32;
    fn SecItemUpdate(query: *const AnyObject, changes: *const AnyObject) -> i32;
    fn SecItemDelete(query: *const AnyObject) -> i32;
    static kSecClass: *const AnyObject;
    static kSecClassGenericPassword: *const AnyObject;
    static kSecAttrAccount: *const AnyObject;
    static kSecAttrService: *const AnyObject;
    static kSecValueData: *const AnyObject;
    static kSecReturnData: *const AnyObject;
    static kSecMatchLimit: *const AnyObject;
    static kSecMatchLimitOne: *const AnyObject;
}

const NOT_FOUND: i32 = -25300;

unsafe fn put(dictionary: &AnyObject, key: *const AnyObject, value: *const AnyObject) {
    let _: () = msg_send![dictionary, setObject: value, forKey: key];
}

unsafe fn query(key: &str) -> Retained<AnyObject> {
    let query: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), new];
    let key = NSString::from_str(key);
    let service = NSString::from_str("perry");
    put(&query, kSecClass, kSecClassGenericPassword);
    put(&query, kSecAttrAccount, Retained::as_ptr(&key).cast());
    put(&query, kSecAttrService, Retained::as_ptr(&service).cast());
    query
}

/// Updates an existing item rather than replacing it, which keeps its access list: macOS
/// would otherwise ask the user again after each new signature of the program.
fn save(key: &str, value: &str) {
    unsafe {
        let data: Retained<AnyObject> = msg_send![
            class!(NSData),
            dataWithBytes: value.as_ptr().cast::<c_void>(),
            length: value.len()
        ];
        let changes: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), new];
        put(&changes, kSecValueData, &*data);
        if SecItemUpdate(&*query(key), &*changes) == NOT_FOUND {
            let item = query(key);
            put(&item, kSecValueData, &*data);
            SecItemAdd(&*item, std::ptr::null_mut());
        }
    }
}

fn get(key: &str) -> Option<String> {
    unsafe {
        let query = query(key);
        let yes: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: true];
        put(&query, kSecReturnData, &*yes);
        put(&query, kSecMatchLimit, kSecMatchLimitOne);
        let mut data = std::ptr::null_mut();
        if SecItemCopyMatching(&*query, &mut data) != 0 {
            return None;
        }
        // The result is ours to release.
        let data = Retained::from_raw(data)?;
        let bytes: *const c_void = msg_send![&*data, bytes];
        let length: usize = msg_send![&*data, length];
        if length == 0 {
            return Some(String::new());
        }
        let bytes = std::slice::from_raw_parts(bytes.cast::<u8>(), length);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn delete(key: &str) {
    unsafe { SecItemDelete(&*query(key)) };
}

perry_ui::export_keychain!(self);
