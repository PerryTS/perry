### Fixed
- `MessagePort` `close` events fire in Node's order: ports closed in one turn last-closed first, each peer in the next turn. Message listeners of several ports, and of several `BroadcastChannel`s, run in creation order, and two ports that keep answering each other no longer starve timers (#15895).
