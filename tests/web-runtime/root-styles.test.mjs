// The reset stylesheet: it applies under a strict style CSP and gives way to the page's CSS.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { assertStyles, compile, eachEngine, program, workspace } from "./harness.mjs";

describe("root styles", () => {
    const dir = compile(workspace(), program("visibility.ts"));
    const context = { viewport: { width: 400, height: 60 } };
    const scroll = page => page.evaluate(() => {
        scrollTo(0, 1000);
        return scrollY;
    });

    eachEngine(({ open }) => {
        test("the reset applies under style-src 'self' without a violation", async t => {
            const { page } = await open(t, dir, {
                csp: "style-src 'self'",
                context,
                init: () => {
                    globalThis.violations = [];
                    addEventListener("securitypolicyviolation", event => violations.push(event.violatedDirective));
                },
            });
            await page.getByRole("button", { name: "Flip" }).waitFor({ state: "attached" });
            assert.deepEqual(await page.evaluate(() => violations), []);
            await assertStyles(page.locator("body"), { overflow: "hidden", margin: "0px", height: "60px" });
            await assertStyles(page.locator("#perry-root"), { display: "flex", overflow: "hidden" });
            assert.equal(await scroll(page), 0);
        });

        test("the page's CSS can let the document scroll", async t => {
            const css = "<style>html, body { height: auto; overflow: visible } #perry-root { overflow: visible }</style>";
            const html = readFileSync(join(dir, "index.html"), "utf8").replace("<pre", css + "<pre");
            assert.ok(html.includes(css));
            const { page } = await open(t, dir, {
                context,
                routes: { "**/index.html": route => route.fulfill({ contentType: "text/html", body: html }) },
            });
            await page.getByRole("button", { name: "Flip" }).waitFor({ state: "attached" });
            for (const root of ["html", "body", "#perry-root"]) await assertStyles(page.locator(root), { overflow: "visible" });
            assert.ok(await scroll(page) > 0);
        });
    });
});
