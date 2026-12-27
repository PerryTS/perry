use objc2::{ClassType, sel};
use perry_runtime as _;
use perry_ui_apple::widgets::webview::PerryWebViewDelegate;

#[test]
fn media_capture_uses_webkit_permission_prompt() {
    let class = PerryWebViewDelegate::class();
    assert!(
        class
            .instance_method(sel!(webView:decidePolicyForNavigationAction:decisionHandler:))
            .is_some()
    );
    assert!(class
        .instance_method(sel!(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))
        .is_none());
}
