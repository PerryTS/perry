// A program's own exports that share a name with a compiler builtin. The `try`
// keeps the calls from being inlined.
export function getAppVersion(value: number): string {
    try { return "own version " + value; } finally {}
}
export function gc(value: string): string {
    try { return "own gc " + value; } finally {}
}
