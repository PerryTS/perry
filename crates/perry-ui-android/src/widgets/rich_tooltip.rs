//! A rich tooltip is a `PopupWindow` over a long press, whose duration belongs to the system. A
//! touch outside dismisses it.

use crate::jni_bridge;
use jni::objects::JObject;
use jni::JValue;

pub fn watch(widget: i64, _first: bool) {
    let content = perry_ui::tooltip::get(widget).and_then(|tip| super::get_widget(tip.content));
    let (Some(trigger), Some(content)) = (super::get_widget(widget), content) else {
        return;
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let bridge_class =
            jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let bridge_cls: &jni::objects::JClass = &bridge_class;
        let _ = env.call_static_method(
            bridge_cls,
            jni::jni_str!("setRichTooltip"),
            jni::jni_sig!("(Landroid/view/View;Landroid/view/View;)V"),
            &[
                JValue::Object(trigger.as_obj()),
                JValue::Object(content.as_obj()),
            ],
        );
        if env.exception_check() {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    })
}
