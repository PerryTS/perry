// Inline after ui_dom.js in the loader's scope. Unlike the legacy bridge, the
// host only receives callable functions from the guest callback resolver:
// resolveCallback(id, kind) throws for ID 0, and `kind` only names the widget
// in that error. A text callback also has pending(): an edit is still queued.
// Its `accepted` is the last value the field and the guest agreed on.
function callWasmClosure(callback, ...args) {
  return callback(...args);
}

// The shared font-weight conversion uses the legacy runtime's Math alias.
const __Math = Math;

function createWebDomImports({ getMemory, resolveCallback, reserveInput, onTerminate, onRun, answer }) {
  const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
  // Stacks set display:flex inline. Preserve it without requiring a stylesheet.
  const hiddenDisplays = new WeakMap();

  // One toast at a time, queued, three seconds each.
  const toasts = [];
  let toast, toasting = false;
  function showToast(message) {
    toasts.push(message);
    if (toasting) return;
    toasting = true;
    const drain = () => {
      const next = toasts.shift();
      if (next === undefined) { toasting = false; return; }
      if (!toast) {
        toast = document.createElement("div");
        toast.setAttribute("data-perry-toast", "");
        toast.style.cssText =
          "position:fixed;left:50%;bottom:32px;transform:translateX(-50%);" +
          "background:rgba(28,28,30,0.92);color:#fff;padding:10px 18px;" +
          "border-radius:18px;font:14px -apple-system,system-ui,Segoe UI,Roboto,sans-serif;" +
          "max-width:80vw;box-shadow:0 6px 24px rgba(0,0,0,0.25);" +
          "opacity:0;transition:opacity .18s ease;pointer-events:none;z-index:2147483647;";
        document.body.appendChild(toast);
      }
      toast.textContent = next;
      requestAnimationFrame(() => { toast.style.opacity = "1"; });
      setTimeout(() => {
        toast.style.opacity = "0";
        setTimeout(drain, 200);
      }, 3000);
    };
    drain();
  }

  // A screen reader speaks text added to a live region it already knows, so the
  // first message waits for it to notice the region.
  let announcer;
  function announce(message) {
    const wait = announcer ? 0 : 100;
    if (!announcer) {
      announcer = document.createElement("div");
      announcer.setAttribute("aria-live", "polite");
      announcer.style.cssText =
        "position:fixed;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap;";
      document.body.appendChild(announcer);
    }
    const line = document.createElement("div");
    line.textContent = message;
    setTimeout(() => {
      announcer.appendChild(line);
      setTimeout(() => line.remove(), 5000);
    }, wait);
  }

  // perry_dom_listen's kinds: the DOM event, the widget an error names, the payload.
  const listenerKinds = [
    ["click", "Button", () => []],
    ["input", "TextInput", element => [element.value]],
    ["change", "Picker", element => [element.selectedIndex]],
  ];

  function readString(pointer) {
    if (!pointer) return "";
    // perry-runtime's StringHeader pins byte_len at +4 and the payload at
    // +20. Copy now: growth can detach the buffer and GC can move the string.
    const address = Number(pointer);
    const buffer = getMemory().buffer;
    const length = new DataView(buffer).getUint32(address + 4, true);
    return decoder.decode(new Uint8Array(buffer, address + 20, length));
  }

  // A Rust (ptr, len) UTF-8 slice, valid only during the import.
  function readSlice(pointer, length) {
    return decoder.decode(new Uint8Array(getMemory().buffer, pointer >>> 0, length >>> 0));
  }

  // The widgets added to `element`: a section's legend or a disclosure's summary is its title.
  const children = element => Array.from(element.children).filter(
    child => child.tagName !== "LEGEND" && child.tagName !== "SUMMARY");

  const isTitle = child => child.tagName === "LEGEND" || child.tagName === "SUMMARY";

  // The widget of `stack` at `index` among its widgets without `element`, or null past the end. A
  // title is always first, so the widgets count is known without a scan, and the walk starts from
  // the nearer end: appending and prepending cost O(1), not a pass over every child.
  function widgetAt(stack, element, index) {
    let titles = 0;
    for (let c = stack.firstElementChild; c && isTitle(c); c = c.nextElementSibling) titles++;
    const total = stack.childElementCount - titles - (element.parentNode === stack ? 1 : 0);
    index = Math.max(0, index);
    if (index >= total) return null;
    const skip = c => c === element || isTitle(c);
    if (index < total / 2) {
      let c = stack.firstElementChild;
      for (let seen = -1; c; c = c.nextElementSibling) if (!skip(c) && ++seen === index) return c;
      return null;
    }
    let c = stack.lastElementChild;
    for (let seen = total - 1; c; c = c.previousElementSibling) if (!skip(c) && seen-- === index) return c;
    return null;
  }

  // What appending to `parent` also does: stack sizing, and one grid cell in a ZStack.
  function adopt(parent, child) {
    uiStackItem(parent, child);
    // Not a stylesheet: a Content-Security-Policy can refuse one.
    if (parent.dataset.perryZstack !== undefined) child.style.setProperty("grid-area", "1 / 1");
  }

  // WebKit reveals the selection of a reinserted input after a delay no frame count bounds, more
  // than once, and fires no scroll event on an input to tell. Watches the offset each frame and
  // puts the kept one back when a reveal moves it. Ends at the first user input, at the next
  // move of the element, or after 500 ms, so a program that scrolls the input itself is fought
  // for that long at most.
  const scrollGuards = new WeakMap();
  function keepScroll(element, focused, kept, scroll) {
    const inputs = ["pointerdown", "wheel", "touchstart", "keydown"];
    const until = performance.now() + 500;
    let frame = 0;
    const end = () => {
      cancelAnimationFrame(frame);
      for (const type of inputs) window.removeEventListener(type, end, true);
      scrollGuards.delete(element);
    };
    const watch = () => {
      if (performance.now() >= until) return end();
      if (focused.scrollLeft !== kept.left || focused.scrollTop !== kept.top) scroll();
      frame = requestAnimationFrame(watch);
    };
    for (const type of inputs) window.addEventListener(type, end, true);
    scrollGuards.set(element, end);
    frame = requestAnimationFrame(watch);
  }

  // Moves `element` before `before` in `stack`, keeping focus, selection and scroll of what it
  // holds. `moveBefore` leaves them alone; without it a reinsert drops focus, so it is put back
  // while the page's own focus and blur handlers are kept from seeing the round trip.
  function moveKeepingFocus(stack, element, before) {
    scrollGuards.get(element)?.();
    if (stack.moveBefore) {
      try { stack.moveBefore(element, before); return; } catch {}
    }
    const focused = element.contains(document.activeElement) ? document.activeElement : null;
    const kept = focused && {
      start: focused.selectionStart, end: focused.selectionEnd, direction: focused.selectionDirection,
      left: focused.scrollLeft, top: focused.scrollTop,
    };
    const quiet = event => { if (element.contains(event.target)) event.stopImmediatePropagation(); };
    const events = ["focus", "blur", "focusin", "focusout"];
    for (const type of events) window.addEventListener(type, quiet, true);
    try {
      stack.insertBefore(element, before);
      if (focused) {
        focused.focus({ preventScroll: true });
        if (kept.start !== null) {
          try { focused.setSelectionRange(kept.start, kept.end, kept.direction); } catch {}
        }
        const scroll = () => {
          void focused.scrollWidth; // lay out first, or the offset clamps to 0
          focused.scrollLeft = kept.left;
          focused.scrollTop = kept.top;
        };
        scroll();
        keepScroll(element, focused, kept, scroll);
      }
    } finally {
      for (const type of events) window.removeEventListener(type, quiet, true);
    }
  }

  function addChild(parent, child) {
    perry_ui_widget_add_child(parent, child);
    const stack = uiGet(parent), element = uiGet(child);
    if (stack && element) adopt(stack, element);
  }

  // Reports which part of `element` can be seen, as `"<from> <to>"` in pixels below its top. The
  // ancestors clip it too: a list can be taller than the window and scroll with the page.
  const visibleReports = new WeakMap();
  function watchVisible(element, send) {
    let queued = false;
    const report = () => {
      if (queued) return;
      queued = true;
      requestAnimationFrame(() => {
        queued = false;
        if (send.pending()) return report();
        let top = 0, bottom = innerHeight;
        for (let clip = element.parentElement; clip; clip = clip.parentElement) {
          if (getComputedStyle(clip).overflowY === "visible") continue;
          const box = clip.getBoundingClientRect();
          top = Math.max(top, box.top);
          bottom = Math.min(bottom, box.bottom);
        }
        const start = element.getBoundingClientRect().top;
        send(`${top - start} ${bottom - start}`);
      });
    };
    visibleReports.set(element, report);
    const sizes = new ResizeObserver(report);
    sizes.observe(element);
    sizes.observe(element.parentElement);
    addEventListener("resize", report);
    document.addEventListener("scroll", event => { if (event.target.contains(element)) report(); },
      { capture: true, passive: true });
  }

  const appleKeys = /Mac|iP/.test(globalThis.navigator?.platform ?? "");

  function listen(listener, widget) {
    const invoke = resolveCallback(listener, widget);
    if (typeof invoke !== "function") throw new TypeError("Expected a callable handler");
    return invoke;
  }

  // Lends `text` to the guest's input buffer and returns its length, or -1.
  function lend(text) {
    const bytes = new TextEncoder().encode(text);
    const at = reserveInput(bytes.length) >>> 0;
    if (!at) return -1;
    new Uint8Array(getMemory().buffer, at, bytes.length).set(bytes);
    return bytes.length;
  }

  // Frames go out one at a time: a slow handler skips frames instead of queueing them.
  const frameStreams = new WeakMap();
  function cameraFrames(video, send) {
    const stream = frameStreams.get(video) ?? {};
    frameStreams.set(video, stream);
    stream.send = send;
    if (stream.running || !send) return;
    stream.running = true;
    let shown = -1;
    const tick = () => {
      if (!stream.send) return void (stream.running = false);
      const { videoWidth: width, videoHeight: height, currentTime } = video;
      if (video.srcObject && currentTime !== shown && video.readyState >= video.HAVE_CURRENT_DATA
          && width && height && !stream.send.pending()) {
        shown = currentTime;
        stream.send(`f ${width} ${height}`);
      }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  function cameraFrame(video, pointer, width, height) {
    const stream = frameStreams.get(video);
    if (!video.srcObject || video.videoWidth !== width || video.videoHeight !== height) return 0;
    stream.canvas ??= document.createElement("canvas");
    stream.canvas.width = width;
    stream.canvas.height = height;
    const context = stream.canvas.getContext("2d", { willReadFrequently: true });
    context.drawImage(video, 0, 0);
    const rgba = context.getImageData(0, 0, width, height).data;
    const rgb = new Uint8Array(getMemory().buffer, pointer >>> 0, width * height * 3);
    for (let from = 0, to = 0; to < rgb.length; from += 4, to += 3) {
      rgb[to] = rgba[from];
      rgb[to + 1] = rgba[from + 1];
      rgb[to + 2] = rgba[from + 2];
    }
    return 1;
  }

  // WebView. Its page is scriptable and guardable only while it is same-origin.
  const webviews = new WeakMap();
  const absolute = url => { try { return new URL(url, document.baseURI).href; } catch { return url; } };
  const crossOrigin = url => { try { return new URL(url, document.baseURI).origin !== location.origin; } catch { return true; } };
  const framePage = frame => {
    try {
      const page = frame.contentWindow;
      page.location.href;
      return page;
    } catch { return null; }
  };
  // A host name as URL parsing spells it, or null for an entry that is not one.
  const domainName = entry => {
    try {
      const url = new URL(`http://${entry}`);
      return url.href === `http://${url.hostname}/` ? url.hostname : null;
    } catch { return null; }
  };
  // Exact host, or a subdomain of a named one. A blob: URL counts as its origin.
  function allowedByDomains(view, address) {
    if (!view.domains) return true;
    let url;
    try {
      url = new URL(address, document.baseURI);
      if (url.protocol === "blob:") {
        url = new URL(url.pathname);
        if (url.protocol !== "http:" && url.protocol !== "https:") return false;
      }
    } catch { return false; }
    const host = url.hostname, numeric = /^[\d.]+$|^\[/.test(host);
    return host !== "" && view.domains.some(domain =>
      domain !== null && (host === domain || (!numeric && host.endsWith(`.${domain}`))));
  }
  const UNSUPPORTED = "not supported on the web for cross-origin pages";

  // Asks the guest while it waits. A page that may not load is not asked for.
  function approve(view, url) {
    view.verdict = false;
    if (allowedByDomains(view, url)) view.send.now(`? ${url}`);
    return view.verdict;
  }

  // Links, forms and scripts. A history step cannot be cancelled here, so
  // `goBack` and `goForward` ask before they take it.
  function watchPage(view, page) {
    view.watch?.abort();
    view.watch = new AbortController();
    page.navigation.addEventListener("navigate", event => {
      if (!event.cancelable || event.destination.sameDocument || event.navigationType === "traverse") return;
      const url = event.destination.url;
      if (!approve(view, url)) return event.preventDefault();
      if (crossOrigin(url)) {
        event.preventDefault();
        view.send(`! ${UNSUPPORTED}`);
      }
    }, { signal: view.watch.signal });
  }

  function loadFrame(frame, view, url) {
    view.watch?.abort();
    view.target = url;
    view.loaded = false;
    frame.src = url;
  }

  function frameLoaded(frame, view) {
    if (!view.target) return;
    const page = framePage(frame);
    // The empty document a frame starts with, or one it was blanked to.
    if (page?.location.href === "about:blank" && view.target !== "about:blank") return;
    view.loaded = true;
    if (view.guarded && (!page || !allowedByDomains(view, page.location.href))) {
      frame.src = "about:blank";
      if (!page) view.send(`! ${UNSUPPORTED}`);
      return;
    }
    if (view.guarded) watchPage(view, page);
    view.send(`+ ${page ? page.location.href : view.target}`);
  }

  function clearCookies(page) {
    const paths = ["/"];
    let path = "";
    for (const part of page.location.pathname.split("/").filter(Boolean)) {
      path += `/${part}`;
      paths.push(path, `${path}/`);
    }
    for (const pair of page.document.cookie.split(";")) {
      const name = pair.split("=")[0].trim();
      for (const at of paths) page.document.cookie = `${name}=; Max-Age=0; path=${at}`;
    }
  }

  // The op codes of `web_ui/webview.rs`. -1: cross-origin. -2: no Navigation API.
  function webview(frame, op, text) {
    const view = webviews.get(frame);
    if (!view) return 0;
    // Before the first load there is only the address the program asked for.
    const cross = () => view.loaded ? !framePage(frame) : Boolean(view.target) && crossOrigin(view.target);
    const page = () => view.loaded ? framePage(frame) : null;
    const guard = () => {
      if (!("navigation" in window)) return -2;
      if (view.target && crossOrigin(view.target)) return -1;
      view.guarded = true;
      return 0;
    };
    const travel = direction => {
      const navigation = page()?.navigation;
      if (!navigation?.[direction === "back" ? "canGoBack" : "canGoForward"]) return;
      // Not inside the guest call: the guest is asked about the step.
      setTimeout(() => {
        const step = direction === "back" ? -1 : 1;
        const entry = navigation.entries()[navigation.currentEntry.index + step];
        if (view.guarded && !approve(view, entry.url)) return;
        // WebKit rejects `navigation.back()` in a frame.
        page().history[direction]();
      });
    };
    switch (op) {
      case 0: {
        const url = absolute(text);
        if (view.guarded && crossOrigin(url)) return -1;
        view.target ??= url;
        view.send(`> ${url}`);
        return 0;
      }
      case 1: loadFrame(frame, view, text); return 0;
      case 2: return allowedByDomains(view, text) ? 1 : 0;
      case 3: view.verdict = true; return 0;
      case 4: view.domains = text.split("\n").map(domainName); return guard();
      case 5: return guard();
      case 6:
        if (page()) setTimeout(() => page()?.location.reload());
        else if (view.target) loadFrame(frame, view, view.target);
        return 0;
      case 7: travel("back"); return 0;
      case 8: travel("forward"); return 0;
      case 9: return page()?.navigation?.canGoBack ? 1 : 0;
      case 10:
        if (cross()) return -1;
        // Later, so that a page it navigates can ask the guest.
        setTimeout(() => {
          let result = "";
          try {
            const value = framePage(frame)?.eval(text);
            if (value !== undefined && value !== null) result = String(value);
          } catch {}
          view.send(`= ${result}`);
        });
        return 0;
      case 11:
        if (cross()) return -1;
        clearCookies(framePage(frame) ?? window);
        return 0;
      default: throw new Error(`Unknown WebView operation ${op}`);
    }
  }

  // A browser asks the user before a page reads the clipboard, so a read with
  // neither a gesture nor a grant would hold the program on that prompt.
  async function readClipboard() {
    try {
      if (!navigator.userActivation?.isActive
          && (await navigator.permissions.query({ name: "clipboard-read" })).state !== "granted") return -1;
      const text = await navigator.clipboard.readText();
      return text ? lend(text) : -1;
    } catch {
      return -1;
    }
  }

  // perry_dom_on's events, in the order of the Rust host's `On`.
  const domEvents = [
    (element, invoke) => element.addEventListener("dblclick", () => invoke()),
    (element, invoke) => {
      element.addEventListener("mouseenter", () => invoke(1));
      element.addEventListener("mouseleave", () => invoke(0));
    },
    (element, invoke) => element.addEventListener("keydown", event => {
      if (event.key === "Enter" && !event.isComposing) invoke();
    }),
    (element, invoke) => element.addEventListener("focus", () => invoke()),
    // A Toggle's checkbox is the control; its wrapper would hear each click twice.
    (element, invoke) => {
      (element._inp || element).addEventListener("click", () => invoke());
      if (element._inp || element.tagName === "BUTTON") return;
      element.style.cursor = "pointer";
      if (!element.hasAttribute("tabindex")) element.tabIndex = 0;
      if (!element.hasAttribute("role")) element.setAttribute("role", "button");
      element.addEventListener("keydown", event => {
        if (event.target !== element || (event.key !== "Enter" && event.key !== " ")) return;
        event.preventDefault();
        invoke();
      });
    },
    // A focused node loses focus to a press or a focus elsewhere, not to hiding.
    (element, invoke) => {
      let held = false;
      element.addEventListener("focus", () => held = true);
      for (const type of ["pointerdown", "focusin"]) document.addEventListener(type, event => {
        const inside = element.contains(event.target);
        if (held && !inside && element.checkVisibility()) invoke();
        held = inside;
      }, true);
    },
    // A native app is active once launched.
    (_, invoke) => {
      invoke();
      document.addEventListener("visibilitychange", () => {
        if (!document.hidden) invoke();
      });
    },
    // Queued callbacks cannot run while the page unloads: the session calls it.
    (_, invoke) => onTerminate(invoke.id),
  ];

  // A Rust slice of f64, valid only during the import.
  const readNumbers = (pointer, count) =>
    Array.from(new Float64Array(getMemory().buffer, pointer >>> 0, count >>> 0));

  // A canvas draws in CSS pixels on a backing store at the screen's density.
  const contexts = new WeakMap();
  function context2d(canvas) {
    let context = contexts.get(canvas);
    if (!context) {
      const ratio = globalThis.devicePixelRatio || 1;
      canvas.width *= ratio;
      canvas.height *= ratio;
      context = canvas.getContext("2d");
      context.scale(ratio, ratio);
      contexts.set(canvas, context);
    }
    return context;
  }

  // Rust allocates even handles in the same table: the host takes the odd ones.
  uiAlloc = element => {
    const handle = uiNextHandle;
    uiNextHandle += 2;
    uiHandles.set(handle, element);
    return handle;
  };

  async function loadImage(node, url) {
    const image = document.createElement("img");
    image.src = url;
    try { await image.decode(); } catch { return 0; }
    uiHandles.set(node, image);
    return 1;
  }

  // A camera's pending or live stream; stopping drops the request too.
  const cameras = new WeakMap();
  async function camera(video, action) {
    if (action === 2) return video.pause();
    if (action === 3) return video.play().catch(() => {});
    if (action === 0) {
      cameras.delete(video);
      for (const track of video.srcObject?.getTracks() ?? []) track.stop();
      video.srcObject = null;
      return;
    }
    if (cameras.has(video)) return;
    const request = {};
    cameras.set(video, request);
    let stream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "environment" } });
      if (cameras.get(video) !== request) {
        for (const track of stream.getTracks()) track.stop();
        return;
      }
      // The attribute does not mute a video that is not parsed from HTML.
      video.muted = true;
      video.srcObject = stream;
      await video.play();
    } catch (error) {
      for (const track of stream?.getTracks() ?? []) track.stop();
      if (stream && video.srcObject === stream) video.srcObject = null;
      if (cameras.get(video) === request) cameras.delete(video);
      console.warn(`cameraStart: ${error.message}`);
    }
  }

  // The 5x5 average around the frame pixel that `object-fit: cover` shows at
  // (x, y) of the view, clamped to the frame as natively.
  let sampler;
  function sampleColor(video, x, y) {
    const { videoWidth: width, videoHeight: height, clientWidth, clientHeight } = video;
    // Metadata gives a size before there is a frame to read.
    if (video.readyState < video.HAVE_CURRENT_DATA || !width || !height) return -1;
    const scale = Math.max(clientWidth / width, clientHeight / height) || 1;
    const around = (position, view, frame) => {
      const shown = Math.min(1, Math.max(0, position)) * view - (view - frame * scale) / 2;
      const at = Math.min(frame - 1, Math.max(0, Math.floor(shown / scale)));
      const from = Math.max(0, at - 2);
      return [from, Math.min(frame, at + 3) - from];
    };
    const [left, columns] = around(x, clientWidth || width, width);
    const [top, rows] = around(y, clientHeight || height, height);
    sampler ??= Object.assign(document.createElement("canvas"), { width: 5, height: 5 })
      .getContext("2d", { willReadFrequently: true });
    sampler.drawImage(video, left, top, columns, rows, 0, 0, columns, rows);
    const { data } = sampler.getImageData(0, 0, columns, rows);
    const [r, g, b] = [0, 1, 2].map(channel => {
      let sum = 0;
      for (let i = channel; i < data.length; i += 4) sum += data[i];
      return Math.floor(sum / (columns * rows));
    });
    return r * 65536 + g * 256 + b;
  }

  // Perry's modifier bits.
  const modifiers = event => event.metaKey | event.shiftKey << 1 | event.altKey << 2 | event.ctrlKey << 3;

  // A route is `location.pathname + search + hash`.
  const route = () => location.pathname + location.search + location.hash;
  const pushRoute = url => {
    if (url.href !== location.href) history.pushState(null, "", url.href);
  };

  // perry-dispatch's Text, textSetString and widgetAddChild take raw Str
  // pointers and Widget handles. Native lowering expands App and stacks
  // into positional calls, not the legacy options/children forms.
  return {
    __proto__: null,
    perry_ui_text_create(text) {
      return BigInt(perry_ui_text_create(readString(text)));
    },
    perry_ui_text_set_string(widget, text) {
      perry_ui_text_set_string(Number(widget), readString(text));
    },
    perry_ui_text_set_color(widget, r, g, b, a) {
      perry_ui_text_set_color(Number(widget), r, g, b, a);
    },
    perry_ui_text_set_font_family(widget, family) {
      perry_ui_set_font_family(Number(widget), readString(family));
    },
    perry_ui_text_set_font_size(widget, size) {
      perry_ui_set_font_size(Number(widget), size);
    },
    perry_ui_text_set_font_weight(widget, size, weight) {
      perry_ui_text_set_font_weight(Number(widget), size, weight);
    },
    perry_ui_widget_set_background_color(widget, r, g, b, a) {
      perry_ui_set_background(Number(widget), r, g, b, a);
    },
    perry_ui_widget_set_corner_radius(widget, radius) {
      perry_ui_set_corner_radius(Number(widget), radius);
    },
    perry_ui_widget_set_edge_insets(widget, top, left, bottom, right) {
      perry_ui_widget_set_edge_insets(Number(widget), top, left, bottom, right);
    },
    perry_ui_widget_set_max_width(widget, width) {
      perry_ui_widget_set_max_width(Number(widget), width);
    },
    perry_ui_widget_set_shadow(widget, r, g, b, a, blur, offsetX, offsetY) {
      perry_ui_widget_set_shadow(Number(widget), r, g, b, a, blur, offsetX, offsetY);
    },
    perry_ui_widget_set_border_color(widget, r, g, b, a) {
      perry_ui_widget_set_border_color(Number(widget), r, g, b, a);
    },
    perry_ui_widget_set_border_width(widget, width) {
      perry_ui_widget_set_border_width(Number(widget), width);
    },
    perry_ui_widget_set_opacity(widget, opacity) {
      perry_ui_set_opacity(Number(widget), opacity);
    },
    perry_ui_widget_set_enabled(widget, enabled) {
      // Inline boolean styles carry the unboxed TAG_FALSE payload (3), not integer zero.
      perry_ui_set_enabled(Number(widget), enabled !== 0n && enabled !== 3n);
    },
    perry_ui_widget_set_tooltip(widget, text) {
      perry_ui_set_tooltip(Number(widget), readString(text));
    },
    perry_ui_set_widget_hidden(widget, hidden) {
      const element = uiGet(Number(widget));
      if (!element) return;
      element.hidden = hidden !== 0n;
      const style = element.style;
      if (element.hidden) {
        if (!hiddenDisplays.has(element)) {
          hiddenDisplays.set(element, [style.display, style.getPropertyPriority("display")]);
        }
        style.setProperty("display", "none", "important");
      } else if (hiddenDisplays.has(element)) {
        const [display, priority] = hiddenDisplays.get(element);
        style.setProperty("display", display, priority);
        hiddenDisplays.delete(element);
      }
    },
    perry_ui_widget_add_child(parent, child) {
      addChild(Number(parent), Number(child));
    },
    perry_ui_vstack_create(spacing) {
      return BigInt(perry_ui_vstack_create(spacing));
    },
    perry_ui_hstack_create(spacing) {
      return BigInt(perry_ui_hstack_create(spacing));
    },
    perry_ui_spacer_create() {
      return BigInt(perry_ui_spacer_create());
    },
    perry_ui_divider_create() {
      return BigInt(perry_ui_divider_create());
    },
    // Widgets built in Rust live in the same handle table as the `ui_dom.js` ones.
    perry_dom_create(node, tag, length) {
      uiHandles.set(node, document.createElement(readSlice(tag, length)));
    },
    perry_dom_set_text(node, text, length) {
      const element = uiGet(node);
      if (element) element.textContent = readSlice(text, length);
    },
    perry_dom_set_attribute(node, name, nameLength, value, valueLength) {
      const element = uiGet(node);
      // A Toggle's checkbox is its control: a screen reader ignores the wrapper.
      (element?._inp || element)?.setAttribute(readSlice(name, nameLength), readSlice(value, valueLength));
    },
    perry_dom_set_style(node, name, nameLength, value, valueLength) {
      uiGet(node)?.style.setProperty(readSlice(name, nameLength), readSlice(value, valueLength));
    },
    perry_dom_set_property(node, name, length, value) {
      const element = uiGet(node);
      if (!element) return;
      const key = readSlice(name, length);
      // A Toggle's checkbox holds its state; layout properties belong to the wrapper.
      ((key === "checked" && element._inp) || element)[key] = value;
      // A date the input cannot hold empties it, so the date before stays.
      if (key === "valueAsNumber") {
        if (element.value === "") element.value = element._perryDate ?? "";
        else element._perryDate = element.value;
      }
    },
    perry_dom_get_property(node, name, length) {
      return Number(uiGet(node)?.[readSlice(name, length)] ?? 0);
    },
    perry_dom_insert(parent, child, index) {
      const stack = uiGet(parent), element = uiGet(child);
      if (!stack || !element) return;
      // An attached child moves; `index` then counts the children without it.
      const before = widgetAt(stack, element, index);
      if (element.parentNode === stack) moveKeepingFocus(stack, element, before);
      else stack.insertBefore(element, before);
      adopt(stack, element);
    },
    perry_dom_remove(parent, child) {
      const stack = uiGet(parent), element = uiGet(child);
      if (stack && element && stack.contains(element)) element.remove();
    },
    perry_dom_move(parent, from, to) {
      const stack = uiGet(parent);
      if (!stack) return;
      const items = children(stack);
      if (from < 0 || from >= items.length) return;
      const [item] = items.splice(from, 1);
      item.remove();
      stack.insertBefore(item, items[to] ?? null);
    },
    perry_dom_clear(parent) {
      const element = uiGet(parent);
      if (element) for (const child of children(element)) child.remove();
    },
    perry_dom_restack(node) {
      const stack = uiGet(node);
      if (stack) for (const child of children(stack)) uiStackItem(stack, child);
    },
    perry_dom_push_page(node, page) {
      const stack = uiGet(node), element = uiGet(page);
      if (!stack || !element) return;
      (stack._navStack ??= []).push(Array.from(stack.children));
      stack.replaceChildren(element);
    },
    perry_dom_pop_page(node) {
      const stack = uiGet(node);
      if (stack?._navStack?.length) stack.replaceChildren(...stack._navStack.pop());
    },
    perry_dom_animate(node, name, nameLength, from, fromLength, to, toLength, seconds) {
      const element = uiGet(node);
      if (!element) return;
      const property = readSlice(name, nameLength), target = readSlice(to, toLength);
      const style = element.style;
      style.setProperty(property, style.getPropertyValue(property) || readSlice(from, fromLength));
      style.transition = `${property} ${seconds}s ease`;
      requestAnimationFrame(() => style.setProperty(property, target));
    },
    perry_dom_toast(text, length) {
      showToast(readSlice(text, length));
    },
    perry_dom_announce(text, length) {
      announce(readSlice(text, length));
    },
    perry_dom_on(node, event, listener) {
      const element = node ? uiGet(node) : document;
      if (element) domEvents[event](element, listen(listener, "Event"));
    },
    perry_dom_mount(node, top) {
      const element = uiGet(node);
      if (!element) return;
      // Outside the root, which `App` empties.
      if (top) document.body.insertBefore(element, uiGetRoot());
      else document.body.appendChild(element);
    },
    perry_dom_modal(node, state) {
      const element = uiGet(node);
      if (!element) return;
      if (state === 1) {
        if (element.open) return;
        // Only the app closes it: Escape would leave its callback unanswered.
        element.oncancel = event => event.preventDefault();
        element.showModal();
        return;
      }
      element.close();
      if (state === 2) {
        element.remove();
        // The node and everything inside it: nothing reaches them again.
        for (const [handle, child] of uiHandles) if (element.contains(child)) uiHandles.delete(handle);
      }
    },
    perry_dom_popup(anchor, popover, mode) {
      const from = uiGet(anchor), popup = uiGet(popover);
      if (!from || !popup) return;
      from.addEventListener(mode === 1 ? "contextmenu" : "click", event => {
        event.preventDefault();
        if (!popup.isConnected) document.body.appendChild(popup);
        const box = from.getBoundingClientRect();
        const [x, y] = mode === 1 ? [event.clientX, event.clientY]
          : mode === 2 ? [box.right, box.top] : [box.left, box.bottom];
        popup.style.left = `${x}px`;
        popup.style.top = `${y}px`;
        // Releasing the button that asked for the menu would light-dismiss it.
        if (mode === 1 && event.buttons) {
          addEventListener("pointerup", () => setTimeout(() => popup.showPopover()), { once: true });
        } else popup.showPopover();
      });
      popup.addEventListener("click", event => {
        if (event.target.closest("[data-perry-item]")) popup.hidePopover();
      });
    },
    perry_dom_every(milliseconds, listener) {
      const invoke = listen(listener, "Timer");
      setInterval(() => invoke(), milliseconds);
    },
    perry_dom_value(node) {
      return lend(uiGet(node)?.value ?? "");
    },
    perry_dom_prompt(message, messageLength, initial, initialLength) {
      const answer = prompt(readSlice(message, messageLength), readSlice(initial, initialLength));
      return answer === null ? -1 : lend(answer);
    },
    perry_dom_pick_file(accept, length, mode, listener) {
      const invoke = listen(listener, "FileDialog");
      const input = document.createElement("input");
      input.type = "file";
      input.accept = readSlice(accept, length);
      input.webkitdirectory = mode === 2;
      input.style.display = "none";
      const picked = () => {
        const file = input.files?.[0];
        input.remove();
        if (mode === 2) return invoke(file?.webkitRelativePath.split("/")[0] ?? "");
        if (mode === 0) return invoke(file?.name ?? "");
        if (!file) return invoke("\0");
        const reader = new FileReader();
        reader.onload = () => invoke(`${file.name}\0${reader.result}`);
        reader.onerror = () => invoke(`${file.name}\0`);
        reader.readAsDataURL(file);
      };
      input.addEventListener("change", picked);
      input.addEventListener("cancel", picked);
      // Some browsers ignore click() on a detached file input.
      document.body.appendChild(input);
      input.click();
    },
    perry_dom_location() {
      return lend(route());
    },
    perry_dom_push_url(url, length) {
      pushRoute(new URL(readSlice(url, length), location.href));
    },
    perry_dom_on_route(listener) {
      const invoke = listen(listener, "Router");
      addEventListener("popstate", () => invoke(""));
    },
    perry_dom_link(node, href, length, listener) {
      const invoke = listen(listener, "Link");
      const link = uiGet(node), target = readSlice(href, length);
      if (!link) return;
      // A `javascript:` href would run script on a click; native ignores it too.
      let scheme;
      try { scheme = new URL(target, location.href).protocol; } catch {}
      if (scheme === "javascript:") return;
      link.setAttribute("href", target);
      link.addEventListener("click", event => {
        if (event.defaultPrevented || event.button !== 0
            || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        let url;
        try { url = new URL(link.href, location.href); } catch { return; }
        // Opaque origins (file:, mailto:, data:) all read "null", so they compare equal.
        if (!/^https?:$/.test(url.protocol) || url.origin !== location.origin) return;
        // The browser scrolls to a fragment of this page and fires popstate itself.
        if (url.href.includes("#") && url.pathname === location.pathname
            && url.search === location.search) return;
        try { pushRoute(url); } catch { return; }
        event.preventDefault();
        invoke("");
      });
    },
    perry_dom_on_shortcut(key, length, modifiers, listener, node) {
      const item = node ? uiGet(node) : null;
      const name = readSlice(key, length).toLowerCase();
      const invoke = listen(listener, "Shortcut");
      const primary = modifiers & 1;
      document.addEventListener("keydown", function heard(event) {
        if (item) {
          // A cleared item has no parent, and one in a cleared submenu is under no menu.
          if (!item.parentNode) return document.removeEventListener("keydown", heard);
          let top = item;
          while (top.parentElement) top = top.parentElement;
          if (!item.isConnected && !top.hasAttribute("popover")) return;
        }
        // Exactly these modifiers, as a native menu accelerator matches.
        if (event.key.toLowerCase() !== name
            || event.metaKey !== Boolean(primary && appleKeys)
            || event.ctrlKey !== Boolean(modifiers & 8 || (primary && !appleKeys))
            || event.shiftKey !== Boolean(modifiers & 2)
            || event.altKey !== Boolean(modifiers & 4)) return;
        event.preventDefault();
        invoke();
      });
    },
    perry_dom_on_keys(listener) {
      const invoke = listen(listener, "Key");
      for (const phase of ["down", "up"]) document.addEventListener("key" + phase, event => {
        invoke(`${phase} ${event.code} ${modifiers(event)} ${Number(event.repeat)}`);
      });
    },
    perry_dom_focus(node, focus) {
      const element = node ? uiGet(node) : document.activeElement;
      if (focus) element?.focus();
      else element?.blur();
    },
    perry_dom_clipboard_write(text, length) {
      navigator.clipboard?.writeText(readSlice(text, length)).catch(() => {});
    },
    // Without JSPI the host refuses to start the program before any import runs.
    perry_dom_clipboard_read: WebAssembly.Suspending
      ? new WebAssembly.Suspending(() => answer(readClipboard())) : () => -1,
    perry_dom_canvas(node, name, nameLength, text, textLength, args, count) {
      const element = uiGet(node);
      if (!element) return;
      const context = context2d(element), member = readSlice(name, nameLength);
      const string = readSlice(text, textLength), numbers = readNumbers(args, count);
      if (typeof context[member] !== "function") context[member] = count ? numbers[0] : string;
      else if (textLength) context[member](string, ...numbers);
      else context[member](...numbers);
    },
    perry_dom_canvas_gradient(node, args, count, colors, colorsLength) {
      const element = uiGet(node);
      if (!element) return;
      const context = context2d(element);
      const [x0, y0, x1, y1, ...points] = readNumbers(args, count);
      const gradient = context.createLinearGradient(x0, y0, x1, y1);
      readSlice(colors, colorsLength).split(";").forEach((color, stop) => gradient.addColorStop(stop, color));
      // A separate path: the context's current one stays as the program left it.
      const area = new Path2D();
      for (let i = 0; i < points.length; i += 2) area.lineTo(points[i], points[i + 1]);
      context.save();
      context.fillStyle = gradient;
      context.fill(area);
      context.restore();
    },
    perry_dom_canvas_image(node, image, args, count) {
      const element = uiGet(node), source = uiGet(image);
      if (element && source) context2d(element).drawImage(source, ...readNumbers(args, count));
    },
    perry_dom_load_image: WebAssembly.Suspending
      ? new WebAssembly.Suspending((node, url, length) => answer(loadImage(node, readSlice(url, length))))
      : () => 0,
    perry_dom_on_pick(node, listener) {
      const element = uiGet(node);
      if (!element) return;
      const invoke = listen(listener, "Table");
      element.dataset.perryPicker = "";
      element.addEventListener("click", event => {
        // A control inside a cell keeps its click.
        if (event.target.closest("button,input,select,textarea,a")) return;
        const picked = event.target.closest("[data-perry-pick]");
        // A nested table's rows are its own.
        if (picked?.closest("[data-perry-picker]") !== element) return;
        element.focus({ preventScroll: true });
        invoke(`${picked.dataset.perryPick} ${modifiers(event)}`);
      });
      element.addEventListener("keydown", event => {
        if (event.target !== element || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
        event.preventDefault();
        invoke(`${event.key} ${modifiers(event)}`);
      });
      // A shift-click would otherwise select the text of the rows.
      element.addEventListener("mousedown", event => { if (event.shiftKey) event.preventDefault(); });
    },
    perry_dom_on_visible(node, listener) {
      const element = uiGet(node);
      if (!element) return;
      const report = visibleReports.get(element);
      if (report) report();
      else watchVisible(element, listen(listener, "List"));
    },
    perry_dom_camera(node, action) {
      const video = uiGet(node);
      if (video) camera(video, action);
    },
    perry_dom_camera_sample(node, x, y) {
      const video = uiGet(node);
      return video ? sampleColor(video, x, y) : -1;
    },
    perry_dom_on_tap(node, listener) {
      const element = uiGet(node);
      if (!element) return;
      const invoke = listen(listener, "Camera");
      element.addEventListener("click", event => {
        const box = element.getBoundingClientRect();
        invoke(`${(event.clientX - box.left) / box.width} ${(event.clientY - box.top) / box.height}`);
      });
    },
    perry_dom_camera_frames(node, listener) {
      const video = uiGet(node);
      if (video) cameraFrames(video, listener ? listen(listener, "Camera") : null);
    },
    perry_dom_camera_frame(node, pointer, width, height) {
      const video = uiGet(node);
      return video ? cameraFrame(video, pointer, width, height) : 0;
    },
    perry_dom_webview_create(node, listener) {
      const frame = uiGet(node);
      if (!frame) return;
      const view = { send: listen(listener, "WebView"), target: null, loaded: false, domains: null, guarded: false };
      webviews.set(frame, view);
      frame.addEventListener("load", () => frameLoaded(frame, view));
    },
    perry_dom_webview(node, op, pointer, length) {
      const frame = uiGet(node);
      return frame ? webview(frame, op, readSlice(pointer, length)) : 0;
    },
    // The guest retains the closure and forwards only an opaque i32 ID.
    perry_dom_listen(node, kind, listener) {
      const listened = listenerKinds[kind];
      if (!listened) throw new Error(`Unknown DOM listener kind ${kind}`);
      const [event, widget, payload] = listened;
      const invoke = resolveCallback(listener, widget);
      if (typeof invoke !== "function") throw new TypeError("Expected a callable handler");
      const element = uiGet(node);
      if (!element) throw new Error(`Unknown DOM node ${node}`);
      element._perryCallback = invoke;
      element.addEventListener(event, () => {
        // A native date picker cannot be cleared: an emptied input takes its date back.
        if (element.type === "date") {
          if (element.value === "") {
            element.value = element._perryDate ?? "";
            return;
          }
          element._perryDate = element.value;
        }
        if (element._perryCallback !== undefined) callWasmClosure(element._perryCallback, ...payload(element));
      });
    },
    perry_web_toggle_create(label, callbackId) {
      return BigInt(perry_ui_toggle_create(readString(label), resolveCallback(callbackId, "Toggle")));
    },
    perry_web_slider_create(min, max, callbackId) {
      // The shared helper defaults a falsy maximum to 100. Preserve an explicit zero.
      return BigInt(perry_ui_slider_create(min, String(max), resolveCallback(callbackId, "Slider")));
    },
    perry_web_textfield_create(placeholder, callbackId) {
      return BigInt(perry_ui_textfield_create(readString(placeholder), resolveCallback(callbackId, "TextField")));
    },
    perry_web_textfield_set_string(widget, text) {
      const element = uiGet(Number(widget));
      // A queued edit is newer than this write and reaches the state when it drains.
      if (!element || element._perryCallback?.pending()) return;
      element.value = readString(text);
      if (element._perryCallback) element._perryCallback.accepted = element.value;
    },
    perry_ui_app_create(title, width, height) {
      return BigInt(perry_ui_app_create(readString(title), width, height));
    },
    perry_ui_app_set_body(app, root) {
      perry_ui_app_set_body(Number(app), Number(root));
    },
    perry_ui_app_run(app) {
      perry_ui_app_run();
      onRun(app);
    },
  };
}
