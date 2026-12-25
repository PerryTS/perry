**Importing `throttle` from `es-toolkit/compat` skips hundreds of unused modules.**
When a pure, acyclic barrel repeats a forwarded binding's dependency as a bare
import, Perry collects it only when needed.
