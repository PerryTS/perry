- **perry/ui: the wheel, pointer lock and drag capture (macOS).** `widgetSetOnWheel(widget,
  (dx, dy, x, y) => …)` reports scrolls in points as the web's `WheelEvent.deltaX`/`deltaY`
  (positive is right and down; a line counts 40 points, as in Chrome). `widgetLockPointer(widget)`
  hides the cursor and holds it in the middle of the widget, `unlockPointer()` ends the lock, and
  `onPointerLockLost` fires when the window loses the focus. `onPointerDelta((dx, dy) => …)` gives
  every move of the pointer, locked or not, as the web's `movementX`/`movementY`. While a button
  is held after a press on a widget, its moves and the release keep coming to it, also outside it,
  as a browser captures a drag. The other native backends accept the calls (the callbacks are kept
  but not called yet; the lock returns `false`).
