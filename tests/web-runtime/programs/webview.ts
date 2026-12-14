import {
    App, Button, HStack, VStack, WebView,
    webviewCanGoBack, webviewClearCookies, webviewEvaluateJs, webviewGoBack, webviewGoForward,
    webviewLoadUrl, webviewReload,
} from "perry/ui"

const name = (url: string) => url.split("/").pop()
const attempt = (label: string, run: () => void) => {
    try {
        run()
        console.log(`${label}: ok`)
    } catch (error) {
        console.log(`${label}: ${(error as Error).message}`)
    }
}

const view = WebView({
    url: "inner.html",
    onShouldNavigate: url => {
        console.log(`should ${name(url)}`)
        return !url.includes("denied")
    },
    onLoaded: url => console.log(`loaded ${name(url)}`),
    onError: (code, message) => console.log(`error ${code} ${message}`),
})
const plain = WebView({ url: "https://other.test/plain.html", onLoaded: url => console.log(`plain ${url}`) })
WebView({
    url: "inner.html",
    allowedDomains: ["example.com"],
    onLoaded: () => console.log("unlisted loaded"),
})
attempt("guarded", () => WebView({ url: "https://other.test/", onShouldNavigate: () => true }))
attempt("listed", () => WebView({ url: "https://other.test/", allowedDomains: ["other.test"] }))

const evaluate = (js: string) => webviewEvaluateJs(view, js, result => console.log(`result [${result}]`))

App({
    title: "webview", width: 700, height: 900,
    body: VStack(8, [
        HStack(8, [
            Button("next", () => webviewLoadUrl(view, "next.html")),
            Button("deny", () => webviewLoadUrl(view, "denied.html")),
            Button("cross", () => attempt("cross", () => webviewLoadUrl(view, "https://other.test/x.html"))),
            Button("back", () => webviewGoBack(view)),
            Button("forward", () => webviewGoForward(view)),
            Button("history", () => console.log(`history ${webviewCanGoBack(view)} ${webviewCanGoBack(plain)}`)),
            Button("reload", () => webviewReload(view)),
        ]),
        HStack(8, [
            Button("title", () => evaluate("document.title")),
            Button("nothing", () => evaluate("undefined")),
            Button("broken", () => evaluate("nope(")),
            Button("cookies", () => evaluate("document.cookie")),
            Button("clear", () => attempt("clear", () => webviewClearCookies(view))),
            Button("plain eval", () => attempt("plain eval", () => webviewEvaluateJs(plain, "1", () => {}))),
            Button("plain clear", () => attempt("plain clear", () => webviewClearCookies(plain))),
        ]),
        view,
        plain,
    ]),
})
