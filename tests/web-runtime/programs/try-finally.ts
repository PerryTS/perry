// Flags written in a `try` and negated in its `finally`: the shape Babel emits for
// array destructuring, which crashed the compiler.
function take(next: () => boolean): number {
    let done = true, failed = false
    try {
        if (next()) done = false
        else for (; !(done = next()); done = true);
    } catch (error) {
        failed = true
    } finally {
        try {
            if (!done && next()) return 1
        } finally {
            if (failed) throw 2
        }
    }
    return 3
}
const answers = (...list: boolean[]) => () => list.shift() ?? true
console.log(take(answers(true)), take(answers(false, true, true)), take(answers(false, true, false)))
