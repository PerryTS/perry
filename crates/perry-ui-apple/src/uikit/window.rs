//! The key window and what it presents.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker};
use objc2_ui_kit::{
    UIApplication, UISceneActivationState, UIViewController, UIWindow, UIWindowScene,
};

/// The window that gets the keyboard. On visionOS, where an app can have several scenes, each
/// can have one: the window of the scene in use goes first, then one of a scene on the screen.
pub fn key_window() -> Option<Retained<UIWindow>> {
    let app = UIApplication::sharedApplication(MainThreadMarker::new()?);
    let behind = |window: &Retained<UIWindow>| {
        let background = window.windowScene().map_or(true, |scene| {
            scene.activationState() != UISceneActivationState::ForegroundActive
        });
        // UIUserInterfaceActiveAppearanceActive = 1
        let appearance: isize = unsafe {
            let traits: Retained<AnyObject> = msg_send![&**window, traitCollection];
            msg_send![&*traits, activeAppearance]
        };
        (background, appearance != 1)
    };
    app.connectedScenes()
        .iter()
        .filter_map(|scene| scene.downcast::<UIWindowScene>().ok())
        .flat_map(|scene| scene.windows().to_vec())
        .filter(|window| window.isKeyWindow())
        .min_by_key(behind)
        // A window that belongs to no scene.
        .or_else(|| unsafe { msg_send![&app, keyWindow] })
}

fn presented_by(controller: &UIViewController) -> Option<Retained<UIViewController>> {
    unsafe { msg_send![controller, presentedViewController] }
}

/// True when a modal view controller is presented over the key window's root view controller
/// (StoreKit / ASWebAuthenticationSession / share sheet / Perry alert). Callers gate destructive
/// root-container rebuilds on this and defer them until it returns false.
pub fn system_modal_presented() -> bool {
    key_window()
        .and_then(|window| window.rootViewController())
        .is_some_and(|root| presented_by(&root).is_some())
}

/// The view controller to present another one from: the last of those the key window presents.
pub fn topmost_view_controller() -> Option<Retained<UIViewController>> {
    let mut top = key_window()?.rootViewController()?;
    while let Some(presented) = presented_by(&top) {
        top = presented;
    }
    Some(top)
}
