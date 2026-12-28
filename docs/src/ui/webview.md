# WebView

`WebView` shows a web page inside your window. Use it for a sign-in page, a payment page or help that you
keep online. It works on macOS, iOS, visionOS, Windows, Linux, Android and the web. On tvOS and watchOS nothing
appears.

```ts
{{#include ../../examples/ui/webview/snippets.ts:basic}}
```

`width` and `height` are the first size; the layout around the widget decides the final one.

## Options

| Option | Default | What it does |
|---|---|---|
| `url` | required | The first page |
| `onShouldNavigate(url)` | | Runs before each new page. Return `false` to stop it |
| `onLoaded(url)` | | A page has finished loading |
| `onError(code, message)` | | A page could not load |
| `allowedDomains` | all | Navigates only to these hosts and their subdomains |
| `ephemeral` | `true` | Forget cookies and storage when the app ends |
| `userAgent` | the browser's | Another user agent |
| `width`, `height` | | The first size |

`onShouldNavigate` holds the page until it returns, so keep it short.

`allowedDomains` takes hosts without `https://` and without a port. It filters navigation; it is not a sandbox for
pages that you do not trust.

## Functions

| Function | What it does |
|---|---|
| `webviewLoadUrl(view, url)` | Opens another page |
| `webviewReload(view)` | Loads the page again |
| `webviewGoBack(view)`, `webviewGoForward(view)` | Moves through the history |
| `webviewCanGoBack(view)` | `1` if there is a page to go back to, else `0` |
| `webviewEvaluateJs(view, code, callback)` | Runs JavaScript in the page |
| `webviewClearCookies(view)` | Deletes cookies and storage |

## Sign in with OAuth

Open the sign-in page, wait for the address that ends the sign-in, take the code from it and stop there:

```ts
{{#include ../../examples/ui/webview/snippets.ts:oauth}}
```

## Exchange data with the page

`webviewEvaluateJs` gives your callback the result as text, or an empty text for `null`, `undefined` and errors:

```ts
{{#include ../../examples/ui/webview/snippets.ts:evaluate-js}}
```

The page cannot call your program. To get data out, let the page go to an address that `onShouldNavigate` reads.
Downloads, custom URL schemes and developer tools are not supported either.

## Cookies

By default a page starts without cookies and nothing is kept. To keep the user signed in between two starts:

```ts
{{#include ../../examples/ui/webview/snippets.ts:persistent}}
```

On Android all web views of an app share one store, so a view with `ephemeral: true` empties it when it is
created. Call `webviewClearCookies` before another person signs in.

## What each system needs

- **Windows:** the WebView2 runtime, which current versions of Windows have. `WebView()` waits up to 10 seconds
  for it.
- **Linux:** WebKitGTK 6.0, see [Linux](../platforms/linux.md).
- **macOS, camera and microphone:** the browser engine and the system ask the user; your program does not see the
  question. The app needs the usage texts in its `Info.plist`. With the App Sandbox it also needs the entitlements
  `com.apple.security.device.camera` and `com.apple.security.device.audio-input`. `perry publish` signs with the
  `entitlements` of [`perry.toml`](../cli/perry-toml.md#only-macos). After `perry compile` you sign yourself, and
  `perry run` signs without them.

## In a browser {#web-runtime}

With `--target web` the view is an `<iframe>`, and the browser sets the limits:

- **Many sites refuse to be shown in a frame**, most sign-in pages among them. The view stays empty and `onError`
  does not run. For OAuth, send the whole page to the sign-in instead.
- Your program can look into a page only if it comes from the same origin as the app:

| | Same origin | Another origin |
|---|---|---|
| Loading, `webviewReload`, `onLoaded` | yes | yes; `onLoaded` gets the address that you asked for |
| `onShouldNavigate`, `allowedDomains` | yes | throws |
| `webviewEvaluateJs`, `webviewClearCookies` | yes | throws |
| `webviewGoBack`, `webviewGoForward`, `webviewCanGoBack` | yes | do nothing; `0` |

- `onShouldNavigate` does not see a page that moves on before it has finished loading, or its own `history.back()`.
- A page of the same origin can reach your app. Show only pages that you trust.
- `webviewClearCookies` leaves `localStorage` and IndexedDB, which the app shares with the page.
- `userAgent` and `ephemeral` have no effect.
