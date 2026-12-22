- **`Error.stack` names a throwing function once.** A function whose body
  always throws, called as a value (`fs[0](1, 2)`, `[1].map(plain)`), showed
  its frame twice: its boxed entry cannot tail-call a body that never returns,
  and both frames resolved to the same name. The boxed entry's frame is now
  dropped when the frame below it is its body; recursion keeps every frame.
