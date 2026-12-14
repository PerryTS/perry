// perry/ui WebView over a sandboxed iframe: same-origin pages are scriptable, others are not.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { compile, eachEngine, example, program, until, workspace } from "./harness.mjs";

const button = (page, name) => page.getByRole("button", { name, exact: true });
const unsupported = "not supported on the web for cross-origin pages";
const links = ["next.html", "denied.html", "https://other.test/out.html"];
const routes = { "https://other.test/**": route => route.fulfill({ contentType: "text/html", body: "<p>other</p>" }) };

describe("webview", () => {
    const dir = compile(workspace(), program("webview.ts"));
    const documented = compile(workspace(), example("webview/snippets.ts"));
    for (const name of ["inner", "next", "denied"]) {
        writeFileSync(join(dir, name + ".html"), `<title>${name}</title>`
            + links.map((href, i) => `<a id="l${i}" href="${href}">${i}</a>`).join(" "));
    }

    eachEngine(({ open }) => {
        test("loads, intercepts and scripts same-origin pages", async t => {
            const { page, requested } = await open(t, dir, { routes });
            const lines = () => page.printed().split("\n").filter(Boolean);
            // The lines `act` adds, once there are as many as expected.
            const after = async (act, expected) => {
                const seen = lines().length;
                await act();
                await until(() => lines().slice(seen), expected);
            };
            const click = name => () => button(page, name).click();
            const frame = page.frameLocator("#perry-root iframe").first();
            const link = i => () => frame.locator("#l" + i).click();

            await until(() => ["should inner.html", "loaded inner.html", "plain https://other.test/plain.html"]
                .every(line => lines().includes(line)), true);
            assert.ok(lines().includes(`guarded: ${unsupported}`), page.printed());
            assert.ok(lines().includes(`listed: ${unsupported}`), page.printed());
            assert.equal(await page.locator("#perry-root iframe").first().getAttribute("sandbox"),
                "allow-scripts allow-same-origin allow-forms");

            await after(click("history"), ["history 0 0"]);
            await after(click("title"), ["result [inner]"]);
            await after(click("nothing"), ["result []"]);
            await after(click("broken"), ["result []"]);

            await after(click("next"), ["should next.html", "loaded next.html"]);
            await after(click("history"), ["history 1 0"]);
            await after(click("back"), ["should inner.html", "loaded inner.html"]);
            await after(click("forward"), ["should next.html", "loaded next.html"]);
            await after(click("reload"), ["should next.html", "loaded next.html"]);

            // A vetoed load leaves the page in place, however it was started.
            await after(click("deny"), ["should denied.html"]);
            await after(link(1), ["should denied.html"]);
            await after(link(2), ["should out.html", `error -1 ${unsupported}`]);
            await after(click("cross"), [`cross: ${unsupported}`]);
            await after(click("title"), ["result [next]"]);
            await after(link(0), ["should next.html", "loaded next.html"]);
            assert.ok(!requested.includes("denied.html"), requested.join());

            await page.evaluate(() => document.cookie = "session=1; path=/");
            await after(click("cookies"), ["result [session=1]"]);
            await after(click("clear"), ["clear: ok"]);
            assert.equal(await page.evaluate(() => document.cookie), "");

            await after(click("plain eval"), [`plain eval: ${unsupported}`]);
            await after(click("plain clear"), [`plain clear: ${unsupported}`]);
            assert.ok(!lines().includes("unlisted loaded"), page.printed());
        });

        // Its OAuth view guards a page of another origin.
        test("stops the documented snippets with a clear error", async t => {
            const { page } = await open(t, documented, { routes: { "https://**": routes["https://other.test/**"] } });
            await until(() => page.printed().includes(unsupported), true);
        });
    });
});
