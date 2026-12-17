package com.perry.app

import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat

/** The accessibility properties a program sets that a View has no setter for. */
class PerryAccessibility private constructor() : View.AccessibilityDelegate() {
    var className: String? = null
    var value: String? = null
    var hint: String? = null
    var identifier: String? = null

    override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(host, info)
        className?.let { info.className = it }
        value?.let { AccessibilityNodeInfoCompat.wrap(info).stateDescription = it }
        hint?.let { info.tooltipText = it }
        identifier?.let { info.viewIdResourceName = it }
    }

    companion object {
        fun of(view: View): PerryAccessibility =
            view.accessibilityDelegate as? PerryAccessibility
                ?: PerryAccessibility().also { view.accessibilityDelegate = it }

        /** TalkBack names a role after the widget class; no class stands for a link. */
        fun classOf(role: String): String? = when (role) {
            "button", "link" -> "android.widget.Button"
            "image" -> "android.widget.ImageView"
            "text" -> "android.widget.TextView"
            "textfield" -> "android.widget.EditText"
            "checkbox" -> "android.widget.CheckBox"
            "radio" -> "android.widget.RadioButton"
            "slider" -> "android.widget.SeekBar"
            "list" -> "android.widget.ListView"
            "group" -> "android.view.ViewGroup"
            else -> null
        }
    }
}
