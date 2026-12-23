node:stream: `Stream.call(this)` adds no own methods to an old-style subclass instance, so a `pipe` on the subclass prototype runs. The `send` package answered nothing before.
