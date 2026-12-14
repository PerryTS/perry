// Toggle and Slider against the guest: ordering, bursts, detach and disposal.
// A detached control keeps its callback, as on the native backends.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, dispose, eachEngine, example, program, workspace } from "./harness.mjs";

// Takes a control out of the tree and, a task later, puts it back.
const reattach = element => {
    const node = element.closest("label") || element;
    const parent = node.parentNode;
    node.remove();
    return new Promise(done => setTimeout(() => done(parent.append(node))));
};

const exact = (page, value) => page.getByText(value, { exact: true });

async function checkExample(page, toggle, detach) {
    const input = toggle ? page.getByRole("checkbox", { name: "Enable notifications" })
        : page.getByRole("slider");
    await input.waitFor();
    const label = page.locator("#perry-root div > span");
    assert.equal(await label.innerText(), toggle ? "Enabled: false" : "Value: 50");
    if (toggle) {
        await input.check();
    } else {
        assert.equal(await input.inputValue(), "0");
        await input.fill("37.5");
    }
    await exact(page, toggle ? "Enabled: true" : "Value: 37.5").waitFor();
    if (toggle) await input.uncheck();
    else await input.fill("0");
    let expected = toggle ? "Enabled: false" : "Value: 0";
    await exact(page, expected).waitFor();
    const emit = element => {
        if (element.type === "checkbox") element.click();
        else {
            element.value = "99";
            element.dispatchEvent(new Event("input"));
        }
    };
    const handle = await input.elementHandle();
    if (detach) {
        await handle.evaluate(reattach);
        await handle.evaluate(emit);
        expected = toggle ? "Enabled: true" : "Value: 99";
        await exact(page, expected).waitFor();
    }
    await dispose(page);
    await handle.evaluate(emit);
    assert.equal(await label.innerText(), expected);
}

async function checkMixed(page, detach) {
    const output = page.locator("#output");
    await exact(page, "OFF").waitFor();
    assert.equal(await page.getByRole("slider").getAttribute("max"), "0");
    // Queue the entire burst in one browser turn, before the guest can drain it.
    await page.evaluate(() => {
        const toggle = document.querySelector('input[type="checkbox"]');
        const slider = document.querySelector('input[type="range"]');
        const button = document.querySelector("button");
        window.record = (value, remove = false) => {
            toggle.click();
            slider.value = String(value);
            slider.dispatchEvent(new Event("input"));
            const nodes = remove ? [toggle.closest("label"), slider] : [];
            const parents = nodes.map(node => node.parentNode);
            nodes.forEach(node => node.remove());
            if (remove) window.restore = () => nodes.forEach((node, i) => parents[i].append(node));
            button.click();
        };
        window.record(-1.25);
        window.record(0);
    });
    await exact(page, "Recorded: 2").waitFor();
    const fifo = "toggle boolean true\nslider number -1.25\nrecord true -1.25\n"
        + "toggle boolean false\nslider number 0\nrecord false 0\n";
    assert.equal(await output.textContent(), fifo);
    await page.getByRole("checkbox").check();
    await exact(page, "ON").waitFor();
    let before = fifo + "toggle boolean true\n";
    if (detach) {
        await page.evaluate(() => window.record(-1, true));
        await exact(page, "Recorded: 3").waitFor();
        await page.evaluate(() => (window.restore(), window.record(-1.5)));
        await exact(page, "Recorded: 4").waitFor();
        before += "toggle boolean false\nslider number -1\nrecord false -1\n"
            + "toggle boolean true\nslider number -1.5\nrecord true -1.5\n";
        assert.equal(await output.textContent(), before);
    }
    // An event still queued at disposal never reaches the guest.
    await page.evaluate(() => {
        window.record(-1.5);
        dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false }));
    });
    await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
    await page.evaluate(() => window.record(-2));
    assert.equal(await output.textContent(), before);
    assert.equal(await exact(page, "ON").isVisible(), true);
}

async function checkBurst(page, detach) {
    const output = page.locator("#output");
    await exact(page, "Value: 0").waitFor();
    await page.evaluate(detach => {
        const slider = document.querySelector('input[type="range"]');
        const button = document.querySelector("button");
        const field = document.querySelector('input:not([type="range"])');
        for (let value = 1; value <= 150; value++) {
            slider.value = String(value);
            slider.dispatchEvent(new Event("input"));
            if (!detach && value % 50 === 0) {
                button.click();
                field.value = "t" + value;
                field.dispatchEvent(new Event("input"));
            }
        }
        if (detach) {
            button.click();
            // Remove the slider while most of its input is still queued.
            setTimeout(() => slider.remove(), 20);
            return;
        }
        const later = window.setTimeout.bind(window);
        window.hostTimers = 0;
        window.setTimeout = (...args) => (window.hostTimers++, later(...args));
        later(() => window.midway = document.querySelector("#perry-root").textContent, 0);
    }, detach);
    const lines = (from, to) => Array.from({ length: to - from + 1 },
        (_, i) => `slider ${from + i}\nmicro ${from + i}\n`).join("");
    const click = "click\nmicro click\n";
    if (detach) {
        // Input queued by a control that has since left the tree still runs.
        await exact(page, "Clicks: 1").waitFor();
        assert.equal(await output.textContent(), lines(1, 150) + click);
    } else {
        await exact(page, "Clicks: 3").waitFor();
        await page.waitForFunction(() => document.querySelector("#output").textContent.includes("typed t150"));
        assert.equal(await output.textContent(),
            [1, 51, 101].map(from => lines(from, from + 49) + click + `typed t${from + 49}\n`).join(""));
        assert.equal(await exact(page, "Value: 150").isVisible(), true);
        // The pump neither waits on a timer per event nor holds the page for the whole burst.
        assert.equal(await page.evaluate(() => window.hostTimers), 0);
        assert.equal(await page.evaluate(() => window.midway.includes("Value: 150")), false);
    }
    await dispose(page);
}

describe("controls", () => {
    const root = workspace();
    const cases = [
        ["Toggle example", compile(root, example("widgets/toggle.ts")), (page, detach) => checkExample(page, true, detach)],
        ["Slider example", compile(root, example("widgets/slider.ts")), (page, detach) => checkExample(page, false, detach)],
        ["mixed Toggle, Slider and Button events", compile(root, program("mixed.ts")), checkMixed],
        ["a burst longer than one pump frame", compile(root, program("burst.ts")), checkBurst],
    ];

    eachEngine(({ open }) => {
        for (const [name, dir, verify] of cases) {
            for (const detach of [true, false]) {
                test(name + (detach ? ", detaching the control" : ""), async t => {
                    const { page } = await open(t, dir);
                    await verify(page, detach);
                });
            }
        }
    });
});
