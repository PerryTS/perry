`node-pty` / `@lydell/node-pty` / `bun-pty`: `onExit` reports `signal: 0` for a normal exit on unix, as node-pty's unix binding does, instead of leaving `signal` undefined; Windows keeps `undefined`.
