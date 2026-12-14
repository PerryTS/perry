// The form widgets of perry/ui, with what the native backends report for them.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const pixel = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==", "base64");
const routes = { "**/pixel.png": route => route.fulfill({ contentType: "image/png", body: pixel }) };

describe("forms", () => {
    const dir = compile(workspace(), program("forms.ts"));

    eachEngine(({ open }) => {
        const forms = async t => {
            const { page } = await open(t, dir, { routes });
            const lines = () => page.printed().trimEnd().split("\n");
            const said = line => until(() => lines().includes(line), true);
            const press = name => page.getByRole("button", { name, exact: true }).click();
            await page.getByRole("button", { name: "select", exact: true }).waitFor();
            return { page, lines, said, press };
        };

        test("Picker, WheelPicker and RadioGroup select by index", async t => {
            const { page, said, press } = await forms(t);
            await said("empty -1 -1 -1");
            await said("picked 0 0 0");
            await press("select");
            await said("picked 2 1 2");
            const selects = page.locator("select");
            await selects.nth(1).selectOption({ index: 2 });
            await said("wheel 2");
            await selects.nth(2).selectOption({ index: 0 });
            await said("radio 0");
        });

        test("DatePicker reads and writes ISO dates", async t => {
            const { page, said, press } = await forms(t);
            await said("start 2025-03-01");
            // Years below 100 are literal, not 19xx.
            await said("early 0025-03-01");
            await said("rolled 0100-01-01");
            await press("redate");
            await said("set 2025-01-31");
            await page.locator("input[type=date]").fill("2030-12-24");
            await said("date 2030-12-24");
        });

        test("DatePicker cannot be cleared", async t => {
            const { page, lines, said, press } = await forms(t);
            const date = page.locator("input[type=date]");
            await date.fill("");
            assert.equal(await date.inputValue(), "2025-03-01");
            await press("redate");
            await said("set 2025-01-31");
            await date.fill("");
            assert.equal(await date.inputValue(), "2025-01-31");
            await date.fill("2030-12-24");
            await said("date 2030-12-24");
            assert.deepEqual(lines().filter(line => line.startsWith("date")), ["date 2030-12-24"]);
        });

        test("Disclosure, Label, Image and BloomView build their views", async t => {
            const { page } = await forms(t);
            await page.getByText("inside", { exact: true }).waitFor();
            assert.equal(await page.locator("fieldset > legend").innerText(), "More");
            await page.getByText("Your name", { exact: true }).waitFor();
            await page.getByRole("textbox", { name: "Your name" }).waitFor();
            const image = page.getByRole("img", { name: "A dot" });
            await until(() => image.evaluate(img => img.naturalWidth), 1);
            // An empty text marks a decorative image; no attribute would not.
            assert.equal(await page.locator("img").nth(1).getAttribute("alt"), "");
            assert.deepEqual(await page.locator("canvas").evaluate(c => [c.offsetWidth, c.offsetHeight]), [120, 80]);
        });

        test("TextArea reads and writes its text", async t => {
            const { page, said, press } = await forms(t);
            await said('area ""');
            await press("write");
            await said('area "line one\\nline two"');
            assert.equal(await page.locator("textarea").inputValue(), "line one\nline two");
            // As on native, the input type is left alone.
            assert.equal(await page.getByRole("textbox", { name: "Your name" }).getAttribute("type"), "text");
        });

        test("ProgressView, Toggle and Slider follow values and bound states", async t => {
            const { page, lines, press } = await forms(t);
            const box = page.getByRole("checkbox"), slider = page.getByRole("slider");
            // Binding alone moves nothing, as on native.
            assert.equal(await slider.inputValue(), "0");
            await press("progress");
            await until(() => page.locator("progress").evaluate(p => p.value), 0.25);
            await press("states");
            await until(async () => [await slider.inputValue(), await box.isChecked()], ["7", true]);
            await press("uncheck");
            await until(() => box.isChecked(), false);
            await press("check");
            await until(() => box.isChecked(), true);
            // Writing a widget does not call its handler.
            assert.deepEqual(lines().filter(line => /^(toggled|slid)/.test(line)), []);
        });
    });
});
