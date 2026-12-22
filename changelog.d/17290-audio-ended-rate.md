- **perry/audio: `onEnded` arrives by itself on Apple, and a missing `play()` rate means 1.0.** On
  macOS and iOS a voice's end reached the program only at the next perry/audio call; the module
  now joins the event loop, and a program waits for a voice that will call `onEnded`. `play()`
  turned a rate left out into 0.25, so voices played at a quarter speed and `getPosition` looked
  slow; a missing or non-positive rate is now `1.0` (Apple and miniaudio).
