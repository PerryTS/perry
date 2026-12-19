- **perry/ui: `widgetSetOnResize` (macOS).** `widgetSetOnResize(widget, (width, height) => …)`
  reports the widget's size in points, as a `ResizeObserver` does: once with the size it has
  (after the current event, when the layout has run), then each time its frame changes size. The
  same size is never reported twice. On the other platforms the callback is kept but not called yet.
