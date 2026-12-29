# Call JavaScript of the page

A program built with [`--target web`](web.md) can use functions of the page, for example a drawing library or an API of
the browser that Perry does not have. Declare the function in your program and give it to the program in the page.

In the program:

```typescript,no-test
declare function showMap(id: string, onClick: (x: number, y: number) => void): void;

showMap("map", (x, y) => console.log("clicked", x, y));
```

In `index.html`, before Perry's own script:

```html
<script>
  globalThis.__ffiImports = {
    showMap(id, onClick) {
      document.getElementById(id).addEventListener("click", (e) => onClick(e.x, e.y));
    },
  };
</script>
<script type="module" src="./perry-host.js"></script>
```

The compiler warns about each name that the page must provide, so you see a misspelled one. If the page does not provide
it, the call throws a `TypeError` that you can catch. An error that the function throws also arrives in the program.

Call the function in the module that declares it. Names that begin with `js_` or `perry_` are Perry's own.

## What crosses

| Value | From program to page | From page to program |
|---|---|---|
| number, boolean, `null`, `undefined`, string | the same | the same |
| `bigint` | throws `TypeError` | throws `TypeError` |
| object or array of the program | a copy, like JSON; functions in it stay functions | |
| function of the program | a function that calls it | the same function |
| any other object or function of the page | | a handle, see below |

The page cannot change an object of the program: it only has a copy.

## Handles

A handle stands for an object of the page. Use it like the object: read its properties, call its methods, use `new`,
`for...of`, spread, `String(…)`, `JSON.stringify` and `await`. If you pass it back, the page gets the object itself.

A property that **you** set on a handle stays in the program, and the page does not see it. The page's object lives as long
as your program can reach the handle.

## Functions of the program in the page {#program-functions-on-the-page}

The page can call a function that you gave it at any time, and gets the result at once. The same function is always the same
one in the page, so `removeEventListener` works.

- An error in it reaches the page with its class and message.
- It must not wait: `clipboardRead()`, `loadImage()` and `Bun.sleepSync()` in it end the program. Call them in a
  `setTimeout`.
- The page gets nothing useful from an `async` function, because a promise crosses as a copy.
- While the page has a function of yours, the program does not end, and `beforeExit` and `exit` listeners do not run.
  `process.exit()` ends it.

You do not have to free anything.
