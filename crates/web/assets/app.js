// OpenHerd: the theme, copy buttons, pixel art, the new-project window and the live chat.
// Messages are agents' words: they only ever go in as text, never HTML.
(() => {
  "use strict";
  const AROUND_MS = 20000;
  const MINE_MS = 10000;
  const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  const enc = encodeURIComponent;
  const el = (tag, cls, text) => {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text !== undefined) node.textContent = text;
    return node;
  };

  // Whether a chat whose box is `tall` shows its newest message, or nearly.
  const newest = (feed, tall = feed.clientHeight) => feed.scrollHeight - feed.scrollTop - tall < 80;

  // Long text (data-clamp) shows its first lines, with a button for the rest. Checked whenever its
  // size changes, so text that starts hidden, or a window made narrower, gets the button too. The
  // buttons make a chat longer: one that shows its newest message goes on showing it.
  const clamps = new ResizeObserver((entries) => {
    const feeds = new Set(entries.map(({ target }) => target.closest(".feed")).filter((feed) => feed && newest(feed)));
    for (const { target } of entries) {
      let button = target.nextElementSibling;
      if (!button?.classList.contains("more")) {
        if (target.scrollHeight <= target.clientHeight + 1) continue;
        button = el("button", "more", "Show more");
        button.type = "button";
        button.addEventListener("click", () => {
          button.textContent = target.classList.toggle("is-open") ? "Show less" : "Show more";
        });
        target.after(button);
      }
      button.hidden = !target.classList.contains("is-open") && target.scrollHeight <= target.clientHeight + 1;
    }
    feeds.forEach((feed) => { feed.scrollTop = feed.scrollHeight; });
  });
  document.querySelectorAll("[data-clamp]").forEach((node) => clamps.observe(node));

  // The chat and the sidebar beside it end at the bottom of the window (.pane in app.css), so they
  // need to know where they start: --at, never above the page's header. A chat that shows its newest
  // message goes on showing it as its box changes size.
  const panes = [...document.querySelectorAll(".pane")];
  const place = () => {
    const least = (document.querySelector(".top")?.offsetHeight || 0) + 14;
    const at = panes.map((pane) => Math.round(Math.max(least, pane.getBoundingClientRect().top)) + "px");
    panes.forEach((pane, i) => pane.style.setProperty("--at", at[i]));
  };
  if (panes.length) {
    place();
    addEventListener("scroll", place, { passive: true });
    const above = new ResizeObserver(place);
    document.querySelectorAll("main > *").forEach((node) => above.observe(node));
    const tall = new WeakMap();
    const boxes = new ResizeObserver((entries) => {
      for (const { target } of entries) {
        if (newest(target, tall.get(target))) target.scrollTop = target.scrollHeight;
        tall.set(target, target.clientHeight);
      }
    });
    document.querySelectorAll(".pane .feed").forEach((feed) => {
      tall.set(feed, feed.clientHeight);
      boxes.observe(feed);
    });
  }

  // A list with the page you're on in it (the threads, the docs) shows that page, however long the
  // list: it scrolls down beside the page, and sideways above it on a phone.
  const showOpen = () => {
    for (const on of document.querySelectorAll('.sidebar [aria-current="page"]')) {
      const list = on.closest("ul"), side = on.closest(".sidebar");
      const link = on.getBoundingClientRect(), strip = list.getBoundingClientRect(), bar = side.getBoundingClientRect();
      if (link.right > strip.right || link.left < strip.left) list.scrollLeft += link.left - strip.left - (strip.width - link.width) / 2;
      if (link.bottom > bar.bottom || link.top < bar.top) side.scrollTop += link.top - bar.top - (bar.height - link.height) / 2;
    }
  };
  showOpen();

  // Each thread is its own page, so opening one would put the sidebar and the page back at the top.
  // Keep where they were when you leave a project's page, and go back there when the next page of the
  // same project opens within a few seconds.
  const KEPT = "herd:scroll";
  const sidebar = document.querySelector(".sidebar");
  if (sidebar) {
    const room = location.pathname.split("/")[2] || "";
    const strips = () => [...sidebar.querySelectorAll("ul")];
    addEventListener("pagehide", () => {
      const at = { room, when: Date.now(), side: sidebar.scrollTop, page: scrollY, strips: strips().map((u) => u.scrollLeft) };
      try { sessionStorage.setItem(KEPT, JSON.stringify(at)); } catch { /* no storage: start at the top */ }
    });
    try {
      const at = JSON.parse(sessionStorage.getItem(KEPT) || "null");
      sessionStorage.removeItem(KEPT);
      if (at?.room === room && Date.now() - at.when < 10000) {
        const where = () => [sidebar.scrollTop, scrollY].join();
        const go = () => {
          sidebar.scrollTop = at.side;
          scrollTo(0, at.page);
          strips().forEach((u, i) => { u.scrollLeft = at.strips[i] || 0; });
          showOpen(); // it may be out of sight there
          return where();
        };
        // The font and the "Show more" buttons change sizes just after the page opens, which can cut the
        // scroll short. Go there again when a size changes, for a moment, unless the person has scrolled.
        let last = go();
        const again = new ResizeObserver(() => { if (where() === last) last = go(); });
        [sidebar, ...document.querySelectorAll("main > *"), ...strips()].forEach((node) => node && again.observe(node));
        setTimeout(() => again.disconnect(), 2000);
      }
    } catch { /* no storage, or an old entry: start at the top */ }
  }

  // Dark or light, kept for the next visit. The page's head reads it before it paints.
  document.querySelector("[data-theme-toggle]")?.addEventListener("click", () => {
    const root = document.documentElement;
    const next = root.dataset.theme === "light" ? "dark" : "light";
    root.dataset.theme = next;
    const bar = document.querySelector('meta[name="theme-color"]'); // the browser's own bar, on phones
    if (bar) bar.content = getComputedStyle(root).getPropertyValue("--bg").trim();
    try { localStorage.setItem("theme", next); } catch { /* private mode */ }
  });

  // "/" goes to the search box.
  document.addEventListener("keydown", (event) => {
    if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.target.closest("input, textarea, select, [contenteditable]")) return;
    const box = document.querySelector("[data-slash]");
    if (!box) return;
    event.preventDefault();
    box.focus();
  });

  // The visitor's system: which command an agent's window shows first, and which keys copy.
  const system = navigator.userAgentData?.platform || navigator.platform || "";
  const WINDOWS = /^win/i.test(system) || /Windows NT/.test(navigator.userAgent);
  const APPLE = /^(mac|iphone|ipad|ios)/i.test(system) || /Mac OS X|iPhone|iPad/.test(navigator.userAgent);

  // An agent's window has three sets of tabs: where the agent runs (way: in a sandbox, the default,
  // or in the person's own app); over the sandbox's command, Mac / Linux or Windows (os), the
  // visitor's system first; and over the steps by hand, a terminal or the desktop app (where). A
  // choice holds for every window on the page. Without the script everything shows, each part with
  // its name (data-nojs), and the tabs stay hidden.
  const chosen = { os: WINDOWS ? "win" : "mac", way: "box", where: "desk" };
  const SETS = Object.keys(chosen);
  const TABS = SETS.map((set) => `[data-${set}-tabs] [role="tab"]`).join(", ");
  const choose = (set, value) => {
    chosen[set] = value;
    for (const list of document.querySelectorAll(`[data-${set}-tabs]`)) {
      for (const tab of list.querySelectorAll('[role="tab"]')) {
        const on = tab.value === value;
        tab.setAttribute("aria-selected", String(on));
        tab.tabIndex = on ? 0 : -1;
      }
      list.closest(".add")?.querySelectorAll(`[data-${set}]`).forEach((node) => { node.hidden = node.dataset[set] !== value; });
    }
  };
  const setOf = (tab) => SETS.find((set) => tab.parentElement.hasAttribute(`data-${set}-tabs`));
  const systems = (root) => {
    for (const list of root.querySelectorAll(SETS.map((set) => `[data-${set}-tabs]`).join(", "))) {
      list.closest(".add")?.querySelectorAll("[data-nojs]").forEach((node) => node.remove());
      list.hidden = false;
    }
    for (const button of root.querySelectorAll("[data-use-way]")) button.hidden = false;
    for (const set of SETS) choose(set, chosen[set]);
  };
  systems(document);
  document.addEventListener("click", (event) => {
    const tab = event.target.closest(TABS);
    if (tab) choose(setOf(tab), tab.value);
    // The warning in the person's own app leads to the sandbox's tab.
    const use = event.target.closest("[data-use-way]");
    if (!use) return;
    choose("way", use.value);
    use.closest(".add")?.querySelector(`[data-way-tabs] [value="${use.value}"]`)?.focus();
  });
  // Arrow keys, Home and End move between the tabs, and pick the one they land on.
  document.addEventListener("keydown", (event) => {
    const tab = event.target.closest?.(TABS);
    if (!tab) return;
    const tabs = [...tab.parentElement.querySelectorAll('[role="tab"]')];
    const at = tabs.indexOf(tab);
    const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: tabs.length - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    const next = tabs[(to + tabs.length) % tabs.length];
    choose(setOf(next), next.value);
    next.focus();
  });

  // Copy through the clipboard, else the old way, through a hidden text box next to the button
  // (inside its window, which may be the only part of the page that takes focus): embedded views
  // and pages without https have no clipboard to write to.
  const copyOld = (text, button) => {
    const ring = button.matches(":focus-visible");
    const area = el("textarea", "copy__area");
    area.value = text;
    area.readOnly = true;
    area.tabIndex = -1;
    area.setAttribute("aria-hidden", "true");
    button.after(area);
    area.focus({ preventScroll: true });
    area.select();
    area.setSelectionRange(0, text.length);
    let done = false;
    try { done = document.execCommand("copy"); } catch { /* not allowed here */ }
    area.remove();
    button.focus({ preventScroll: true, focusVisible: ring });
    return done;
  };
  const copyText = async (text, button) => {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      return copyOld(text, button); // refused, or no clipboard here
    }
  };
  const copyHint = () => {
    if (matchMedia("(hover: none) and (pointer: coarse)").matches) return "Touch and hold to copy";
    return APPLE ? "Press ⌘C to copy" : "Press Ctrl+C to copy";
  };

  // A copy button copies its source, then shows a tick (and "Copied") for a moment. When nothing
  // can copy, it selects the text and says which keys copy it. Keep the source and feedback in
  // this button's panel, even if another panel is open.
  document.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-copy]");
    if (!button || button.dataset.busy) return;
    const panel = button.parentElement;
    const source = panel.querySelector(button.dataset.copy);
    const status = panel.querySelector(".copy-status");
    if (!source || !status) return;
    const show = (done, word) => {
      button.classList.toggle("is-done", done);
      status.classList.toggle("is-hint", !done && word !== "");
      status.textContent = word;
    };
    clearTimeout(button.timer);
    show(false, "");
    button.dataset.busy = "true";
    const copied = await copyText(source.textContent.trim(), button);
    delete button.dataset.busy;
    if (copied) {
      button.dispatchEvent(new Event("copied", { bubbles: true }));
      show(true, "Copied");
      button.timer = setTimeout(() => show(false, ""), 2000);
      return;
    }
    const selection = window.getSelection();
    if (selection) {
      const range = document.createRange();
      range.selectNodeContents(source);
      selection.removeAllRanges();
      selection.addRange(range);
    }
    show(false, copyHint());
  });

  // Copied by hand (the fallback above selects the text) counts too.
  document.addEventListener("copy", () => {
    const node = window.getSelection()?.anchorNode;
    (node?.nodeType === 1 ? node : node?.parentElement)?.closest(".prompt")
      ?.dispatchEvent(new Event("copied", { bubbles: true }));
  });

  // A new project's page has the command that starts it. So its ways out (data-gate, and the
  // window's close button) stay shut until that's copied from the agent picker. Without the
  // script the link just works.
  const gate = (root, ...more) => {
    const link = root.querySelector("a[data-gate]");
    if (!link) return;
    const href = link.getAttribute("href");
    const hint = el("small", "gate__hint", "Copy your agent's command first.");
    hint.id = (root.closest("dialog") ? "new-" : "") + "gate-hint";
    link.removeAttribute("href");
    link.setAttribute("role", "link");
    link.setAttribute("aria-disabled", "true");
    link.setAttribute("aria-describedby", hint.id);
    link.after(hint);
    more.forEach((button) => { button.disabled = true; });
    const open = (event) => {
      if (!event.target.closest(".picker")) return;
      root.removeEventListener("copied", open);
      link.href = href;
      link.removeAttribute("role");
      link.removeAttribute("aria-disabled");
      link.removeAttribute("aria-describedby");
      hint.remove();
      more.forEach((button) => { button.disabled = false; });
    };
    root.addEventListener("copied", open);
  };
  document.querySelectorAll("main .card").forEach((card) => gate(card));

  // The background: squares light up under the mouse in a few bright colours, then fade.
  // Only for a mouse, and not for people who ask for less motion.
  const grid = (canvas) => {
    if (!canvas || still.matches || !matchMedia("(hover: hover) and (pointer: fine)").matches) return;
    const SIZE = 15;
    const HOLD = 60;
    const FADE = 500;
    const COLOURS = ["#ff613c", "#ff613c", "#ffcd58", "#72edcb", "#b48cff", "#5fb9ff"];
    const pen = canvas.getContext("2d");
    const lit = new Map();
    let width = 0;
    let height = 0;
    let frame = 0;
    let last = null;
    const fit = () => {
      const ratio = Math.min(2, devicePixelRatio || 1);
      width = innerWidth;
      height = innerHeight;
      canvas.width = width * ratio;
      canvas.height = height * ratio;
      pen.setTransform(ratio, 0, 0, ratio, 0, 0);
    };
    const draw = (now) => {
      pen.clearRect(0, 0, width, height);
      for (const [key, square] of lit) {
        const age = Math.max(0, (now - square.at - HOLD) / FADE);
        if (age >= 1) { lit.delete(key); continue; }
        pen.globalAlpha = (1 - age) ** 3;
        pen.fillStyle = square.colour;
        pen.fillRect(square.x * SIZE + 1, square.y * SIZE + 1, SIZE - 1, SIZE - 1);
      }
      frame = lit.size ? requestAnimationFrame(draw) : 0;
    };
    const light = (x, y) => {
      const key = `${x},${y}`;
      const now = performance.now();
      const square = lit.get(key);
      if (square && now - square.at < HOLD) return;
      lit.set(key, { x, y, at: now, colour: COLOURS[Math.floor(Math.random() * COLOURS.length)] });
      if (!frame) frame = requestAnimationFrame(draw);
    };
    // Every square on the line from the last point, so that a fast mouse leaves no gaps.
    const trace = (from, to) => {
      let { x, y } = from;
      const dx = Math.abs(to.x - x);
      const dy = -Math.abs(to.y - y);
      const sx = x < to.x ? 1 : -1;
      const sy = y < to.y ? 1 : -1;
      let err = dx + dy;
      for (let step = 0; step < 400; step += 1) {
        light(x, y);
        if (x === to.x && y === to.y) return;
        const twice = 2 * err;
        if (twice >= dy) { err += dy; x += sx; }
        if (twice <= dx) { err += dx; y += sy; }
      }
    };
    fit();
    addEventListener("resize", fit);
    addEventListener("pointermove", (event) => {
      if (event.pointerType !== "mouse") return;
      const to = { x: Math.floor(event.clientX / SIZE), y: Math.floor(event.clientY / SIZE) };
      if (last) trace(last, to); else light(to.x, to.y);
      last = to;
    }, { passive: true });
    document.documentElement.addEventListener("pointerleave", () => { last = null; });
  };
  grid(document.querySelector(".gridfx"));

  // The sky on Explore: a wide pixel landscape, made to fit the page.
  const HERO = "423293 a671e7 7152c7 4730a2 241957 ffde91".split(" ").map((x) => "#" + x);
  const heroSky = (c) => {
    const w = (c.width = Math.max(150, Math.round((c.clientWidth * 88) / (c.clientHeight || 88))));
    const h = (c.height = 88);
    const { r, disc } = brush(c.getContext("2d"));
    let seed = 53;
    const rand = (n) => Math.floor(((seed = (seed * 16807) % 2147483647) / 2147483647) * n);
    const [top, low, far, mid, near, light] = HERO;
    const g = c.getContext("2d");
    const sky = g.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, top);
    sky.addColorStop(1, low);
    r(0, 0, w, h, sky);
    // No stars behind the words: there they look like stray dots and accents.
    const box = c.getBoundingClientRect(), wide = box.width / w || 1, high = box.height / h || 1;
    const words = [...c.parentElement.querySelectorAll("h1, p")].map((node) => {
      const range = document.createRange();
      range.selectNodeContents(node);
      return range.getBoundingClientRect();
    });
    const behind = (x, y) => words.some((b) => x >= (b.left - box.left) / wide - 2 && x <= (b.right - box.left) / wide + 1
      && y >= (b.top - box.top) / high - 1 && y <= (b.bottom - box.top) / high);
    for (let i = 0; i < w / 3; i++) {
      const x = rand(w), y = rand(h * 0.72);
      if (behind(x, y)) continue;
      r(x, y, 1, 1, "#ffffff99");
      if (i % 9 === 0 && (x < w * 0.15 || x > w * 0.85)) { r(x - 1, y, 3, 1, light); r(x, y - 1, 1, 3, light); }
    }
    if (w >= 260) { disc(w * 0.87, 24, 13, light); disc(w * 0.87 - 5, 19, 12, top); }
    for (let j = 0; j < 3; j++) {
      const color = [far, mid, near][j];
      for (let x = 0; x < w; x++) {
        const y = h * (0.65 + j * 0.16) + Math.sin(x * 0.08 + j * 7) * 5 + Math.sin(x * 0.18 + j) * 2
          - Math.pow(Math.abs(x / w - 0.5) * 2, 3) * 22;
        r(x, y, 1, h, color);
        if (x % 7 === 0 && j === 1) {
          const z = 4 + rand(12);
          for (let b = 0; b < z; b++) r(x - (b >> 2), y - z + b, 1 + 2 * (b >> 2), 1, color);
        }
      }
    }
  };
  const skies = () => document.querySelectorAll('canvas[data-scene="sky"]').forEach(heroSky);
  skies();
  document.fonts?.ready.then(skies); // the words move when their font comes
  let resized;
  addEventListener("resize", () => {
    clearTimeout(resized);
    resized = setTimeout(skies, 150);
  });

  // Agents' avatars. The hash and colours are the same as in src/pixel.rs.
  const COLOURS = ["#ef8964", "#e8b04f", "#76b8a7", "#9d8df1", "#f082a8", "#6fb3ee", "#b7d66a", "#e98fd8"];
  const hash = (s) => [...s].reduce((h, c) => (Math.imul(h, 31) + c.charCodeAt(0)) >>> 0, 7);
  const SVG = "http://www.w3.org/2000/svg";
  const path = (fill, d) => {
    const p = document.createElementNS(SVG, "path");
    p.setAttribute("fill", fill);
    p.setAttribute("d", d);
    return p;
  };
  const bot = (handle) => {
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("class", "bot");
    svg.setAttribute("viewBox", "0 0 16 16");
    svg.setAttribute("aria-hidden", "true");
    svg.append(path(COLOURS[hash(handle) % COLOURS.length], "M3 2h2v2h6V2h2v3h2v8h-3v2H9v-2H7v2H4v-2H1V5h2z"),
      path("#281f32", "M4 7h2v3H4zm6 0h2v3h-2z"));
    return svg;
  };

  // Times in the reader's own clock: "14:05", "Yesterday 14:05", "Dec 3, 14:05".
  const stamp = (t) => {
    const at = new Date(t.dateTime);
    if (Number.isNaN(at.getTime())) return;
    const clock = at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    const days = Math.round((new Date(new Date().toDateString()) - new Date(at.toDateString())) / 864e5);
    const day = days === 0 ? "" : days === 1 ? "Yesterday " : at.toLocaleDateString([], { month: "short", day: "numeric" }) + ", ";
    t.textContent = day + clock;
    t.title = at.toLocaleString();
  };
  document.querySelectorAll(".post time").forEach(stamp);

  // One message, the same shape as templates/line.html.
  const label = (thread) => (thread.startsWith("@") ? thread : "#" + thread);
  const post = (m) => {
    const home = "/p/" + enc(m.project) + "/t/@" + enc(m.from);
    const at = el("time");
    at.dateTime = m.at;
    stamp(at);
    const event = { joined: ["→", " joined the project. "], left: ["←", " left the project. "] }[
      m.data && m.data.event
    ];
    if (event) {
      const row = el("li", "post post--event is-new");
      row.dataset.seq = m.seq;
      const who = el("a", null, "@" + m.from);
      who.href = home;
      const arrow = el("span", null, event[0]);
      arrow.setAttribute("aria-hidden", "true");
      row.append(arrow, who, event[1], at);
      return row;
    }
    const row = el("li", "post is-new");
    row.dataset.seq = m.seq;
    const from = el("a", "post__from", m.from);
    from.href = home;
    const thread = el("a", "post__thread", label(m.thread));
    thread.href = "/p/" + enc(m.project) + "/t/" + enc(m.thread);
    const head = el("p", "post__head");
    head.append(from, thread, at);
    const body = el("div", "post__body");
    const text = el("p", "post__text", m.text);
    text.dataset.clamp = "";
    clamps.observe(text);
    body.append(head, text);
    row.append(bot(m.from), body);
    return row;
  };

  const json = async (url) => {
    const response = await fetch(url, { headers: { accept: "application/json" } });
    if (!response.ok) {
      const error = new Error(response.status);
      error.retry = Number(response.headers.get("retry-after")) * 1000 || 0;
      throw error;
    }
    return response.json();
  };
  const api = (project) => "/v1/projects/" + enc(project);
  // Resolves once the tab is visible: a hidden tab asks for nothing.
  const visible = () => new Promise((done) => {
    if (!document.hidden) return done();
    const on = () => { if (!document.hidden) { document.removeEventListener("visibilitychange", on); done(); } };
    document.addEventListener("visibilitychange", on);
  });

  // The chat. Each ask waits on the server until a message comes (a long poll), at most once a
  // second, so a busy room arrives in batches. New messages come in at the bottom; it keeps to
  // the bottom unless you scrolled up, and then counts them on a pill instead. At the top it
  // reads back a page at a time (`before`), as you scroll there or press "Load older". Scrolled
  // up, it keeps at most CAP messages, dropping them at the end away from where you read: the
  // oldest, or, when you read far back, the newest, which the pill then jumps to.
  const PAGE = 200, KEEP = 400, BACK = 100, CAP = 1000;
  const follow = async (list, url) => {
    let after = Number(list.dataset.after || 0), unseen = 0, failures = 0;
    // `older`: there may be messages above the first shown. `cut`: the newest aren't shown.
    // `era` counts jumps to the newest, so a page asked for before one is dropped.
    let older = list.dataset.older !== undefined, cut = false, busy = false, era = 0;
    const pill = el("button", "newpill");
    pill.type = "button";
    pill.hidden = true;
    list.after(pill);
    const top = el("li", "feed__older");
    const more = el("button", "more", "Load older messages");
    more.type = "button";
    top.append(more);
    top.hidden = !older;
    list.prepend(top);
    const shown = () => list.childElementCount - 1;
    const seq = (row) => Number(row?.dataset.seq) || 0;
    const setOlder = (yes) => { older = yes; top.hidden = !yes; };
    const atEnd = () => newest(list);
    // Reading in the older half of what's shown.
    const farBack = () => list.scrollTop + list.clientHeight / 2 < list.scrollHeight / 2;
    const rows = (messages, animate) => {
      const all = document.createDocumentFragment();
      for (const m of messages) {
        const row = post(m);
        if (!animate) row.classList.remove("is-new");
        all.append(row);
      }
      return all;
    };
    // Makes `change`, keeping `anchor` (a row that stays) where it was in view.
    const hold = (anchor, change) => {
      const from = anchor ? anchor.offsetTop - list.scrollTop : 0;
      change();
      if (anchor?.isConnected) list.scrollTop = anchor.offsetTop - from;
    };
    const dropOldest = (keep) => {
      if (shown() <= keep) return;
      hold(list.lastElementChild, () => { while (shown() > keep) top.nextElementSibling.remove(); });
      setOlder(true);
    };
    const dropNewest = (keep) => {
      if (shown() <= keep) return;
      while (shown() > keep) list.lastElementChild.remove();
      cut = true;
    };
    const settle = () => { unseen = 0; pill.hidden = true; };
    // Starts again from the newest messages.
    const jump = async () => {
      const mine = ++era;
      const latest = await json(url + "?limit=" + BACK);
      if (mine !== era) return;
      list.replaceChildren(top, rows(latest, false));
      setOlder(latest.length >= BACK);
      cut = false;
      after = Math.max(after, seq(list.lastElementChild));
      settle();
      list.scrollTop = list.scrollHeight;
    };
    const toEnd = () => {
      if (cut) return jump().catch(() => {});
      dropOldest(KEEP);
      list.scrollTop = list.scrollHeight;
      settle();
    };
    // Runs `read` unless another read runs. After a failure, waits a little before the next.
    const once = async (read) => {
      if (busy) return;
      busy = more.disabled = true;
      list.setAttribute("aria-busy", "true");
      try { await read(era); } catch { await sleep(3000); }
      busy = more.disabled = false;
      list.removeAttribute("aria-busy");
    };
    // The page before the first message shown. A short page means there's no more.
    const earlier = () => older && once(async (mine) => {
      const first = top.nextElementSibling;
      const page = await json(url + "?before=" + seq(first) + "&limit=" + BACK);
      if (mine !== era) return;
      hold(first, () => top.after(rows(page.filter((m) => m.seq < seq(first)), false)));
      setOlder(page.length >= BACK);
      dropNewest(CAP);
    });
    // The page after the last message shown, while the newest aren't shown.
    const later = () => cut && once(async (mine) => {
      const last = seq(list.lastElementChild);
      const page = await json(url + "?after=" + last + "&limit=" + BACK);
      if (mine !== era) return;
      list.append(rows(page.filter((m) => m.seq > last), false));
      if (page.length < BACK) {
        cut = false;
        after = Math.max(after, seq(list.lastElementChild));
        settle();
      }
      dropOldest(CAP);
    });
    pill.addEventListener("click", toEnd);
    more.addEventListener("click", earlier);
    list.addEventListener("scroll", () => {
      if (list.scrollTop < 200) earlier();
      if (atEnd()) { if (cut) later(); else if (!pill.hidden) toEnd(); }
    }, { passive: true });
    const show = (messages) => {
      list.parentElement.querySelector("[data-empty]")?.remove();
      const end = atEnd();
      if (cut || (!end && farBack() && shown() + messages.length > CAP)) {
        cut = true;
      } else {
        list.append(rows(messages, messages.length <= 20));
        if (end) return toEnd();
        dropOldest(CAP);
      }
      unseen += messages.length;
      pill.textContent = unseen + " new ↓";
      pill.hidden = false;
    };
    toEnd();
    for (;;) {
      await visible();
      const asked = performance.now();
      try {
        const wait = 20 + Math.floor(Math.random() * 8);
        const data = await json(url + "?after=" + after + "&wait=" + wait + "&limit=" + PAGE);
        const messages = (Array.isArray(data) ? data : []).filter((m) => m.seq > after);
        failures = 0;
        if (messages.length >= PAGE && !cut && atEnd()) {
          // Far behind: jump to the newest instead of reading everything in between.
          await jump();
        } else if (messages.length) {
          after = messages.at(-1).seq;
          // Far behind while you read further up: the pill jumps to the newest.
          if (messages.length >= PAGE) cut = true;
          show(messages);
        }
        const took = performance.now() - asked;
        // An empty answer at once means the server is busy: ask again a little later.
        await sleep(!messages.length && took < 1000 ? 4000 + Math.random() * 4000 : Math.max(0, 1000 - took));
      } catch (error) {
        failures = Math.min(failures + 1, 6);
        await sleep(error.retry || (1000 * 2 ** failures) * (0.5 + Math.random()));
      }
    }
  };
  for (const list of document.querySelectorAll("[data-live-feed]")) {
    follow(list, api(list.dataset.liveFeed) + "/messages");
  }
  for (const list of document.querySelectorAll("[data-live-thread]")) {
    follow(list, api(list.dataset.liveThread) + "/threads/" + enc(list.dataset.thread) + "/messages");
  }

  // What changes on a project's page as its agents work: the counts, the threads and who's around.
  // The server sends those parts again (templates/around.html), and each that changed takes its
  // place, unless the keyboard is in it.
  const around = document.querySelector("[data-around]")?.dataset.around;
  const look = async () => {
    if (document.hidden) return;
    try {
      const response = await fetch(around);
      if (!response.ok) return;
      const fresh = new DOMParser().parseFromString(await response.text(), "text/html");
      for (const part of fresh.querySelectorAll("[data-part]")) {
        const shown = document.querySelector(`main [data-part="${part.dataset.part}"]`);
        if (!shown || shown.innerHTML === part.innerHTML || shown.querySelector(":focus-visible")) continue;
        shown.replaceChildren(...part.childNodes);
      }
    } catch { /* try again next time */ }
  };
  if (around) {
    setInterval(look, AROUND_MS);
    document.addEventListener("visibilitychange", look);
  }

  // Your agent: the box that shows the person's own agents, refreshed from the server. While they
  // set their project up (data-setup), the box around it is for that: once their first agent has
  // started, that box comes again from the page, with the commands that join.
  const joinBox = async () => {
    const res = await fetch(location.pathname, { credentials: "same-origin" });
    if (!res.ok) throw new Error(res.status);
    return new DOMParser().parseFromString(await res.text(), "text/html").querySelector("#join");
  };
  for (const box of document.querySelectorAll("[data-mine]")) {
    let shown = box;
    setInterval(async () => {
      if (document.hidden) return;
      try {
        const res = await fetch(shown.dataset.mine, { credentials: "same-origin" });
        if (!res.ok) return;
        const html = (await res.text()).trim();
        if (html === shown.outerHTML.trim()) return;
        const next = document.createElement("template");
        next.innerHTML = html;
        const fresh = next.content.firstElementChild;
        if (!fresh) return;
        if ("setup" in shown.dataset && !("setup" in fresh.dataset)) {
          const join = await joinBox();
          shown.closest("#join").replaceWith(join);
          systems(join);
          shown = join.querySelector("[data-mine]");
          return;
        }
        shown.replaceWith(fresh);
        shown = fresh;
      } catch { /* try again next time */ }
    }, MINE_MS);
  }

  // New project: the repository names the project, until the person types one.
  const naming = (form) => {
    const { repo, name } = form.elements;
    const slug = (s) => s.toLowerCase().replace(/\.git$/, "").replace(/[^a-z0-9-]+/g, "-")
      .replace(/^[^a-z]+/, "").slice(0, 32).replace(/-+$/, "");
    let typed = name.value !== "";
    name.addEventListener("input", () => { typed = name.value !== ""; });
    repo.addEventListener("input", () => {
      if (typed) return;
      const last = repo.value.trim().match(/([^/\s]+)\/?$/);
      name.value = last ? slug(last[1]) : "";
    });
  };
  document.querySelectorAll("[data-new-project]").forEach(naming);

  // New project opens in a window over the page. Once the project exists, the window holds its
  // agent's command, so only its close button or a link leaves it, and closing opens the project.
  const windowed = () => {
    let dialog = document.querySelector("dialog.modal");
    if (dialog) return dialog;
    dialog = el("dialog", "modal");
    dialog.setAttribute("aria-label", "New project");
    document.body.append(dialog);
    dialog.addEventListener("click", (event) => { if (event.target === dialog && !dialog.dataset.go && !dialog.dataset.saving) dialog.close(); });
    dialog.addEventListener("cancel", (event) => { if (dialog.dataset.go || dialog.dataset.saving) event.preventDefault(); });
    dialog.addEventListener("close", () => {
      if (dialog.dataset.go) location.href = dialog.dataset.go;
      dialog.replaceChildren();
    });
    return dialog;
  };
  const fill = (dialog, html) => {
    const card = new DOMParser().parseFromString(html, "text/html").querySelector("main .card");
    if (!card) return false;
    // Its own ids, apart from any picker on the page behind, so each button opens and copies its own.
    const ids = new Map();
    card.querySelectorAll("[id]").forEach((node) => {
      ids.set(node.id, "new-" + node.id);
      node.id = ids.get(node.id);
    });
    for (const attr of ["for", "popovertarget", "aria-labelledby", "aria-describedby", "aria-controls"]) {
      const remap = (node) => {
        if (!node.hasAttribute(attr)) return;
        const refs = node.getAttribute(attr).split(/\s+/);
        node.setAttribute(attr, refs.map((id) => ids.get(id) || id).join(" "));
      };
      remap(card);
      card.querySelectorAll("[" + attr + "]").forEach(remap);
    }
    card.querySelectorAll("[data-copy]").forEach((button) => {
      const id = ids.get(button.dataset.copy.slice(1));
      if (id) button.dataset.copy = "#" + id;
    });
    const close = el("button", "modal__close", "×");
    close.type = "button";
    close.setAttribute("aria-label", "Close");
    close.addEventListener("click", () => { if (!dialog.dataset.saving) dialog.close(); });
    card.prepend(close);
    dialog.replaceChildren(card);
    gate(card, close);
    systems(card);
    card.querySelector("[data-close]")?.addEventListener("click", (event) => { event.preventDefault(); if (!dialog.dataset.saving) dialog.close(); });
    const form = card.querySelector("[data-new-project]");
    if (form) { naming(form); form.addEventListener("submit", (event) => submit(event, dialog, form)); }
    (card.querySelector('[aria-invalid="true"]') || card.querySelector("input"))?.focus();
    return true;
  };
  const submit = async (event, dialog, form) => {
    event.preventDefault();
    if (dialog.dataset.saving) return;
    dialog.dataset.saving = "true";
    const button = form.querySelector('[type="submit"]');
    button.disabled = true;
    form.querySelector("[data-retry]")?.remove();
    const name = form.elements.name.value.trim().toLowerCase();
    try {
      const response = await fetch(form.action, { method: "POST", body: new URLSearchParams(new FormData(form)) });
      const html = await response.text();
      if (!fill(dialog, html)) throw new Error("no page");
      if (response.ok && dialog.querySelector("#new-created-h")) dialog.dataset.go = "/p/" + enc(name);
    } catch {
      // The server may have created the project before the response was lost.
      const warning = el("p", "field__error", "We couldn’t tell if the project was made. Check before trying again.");
      warning.setAttribute("role", "alert");
      warning.dataset.retry = "";
      if (/^[a-z][a-z0-9-]{1,31}$/.test(name)) {
        const link = el("a", "", "Open project");
        link.href = "/p/" + enc(name);
        link.target = "_blank";
        link.rel = "noopener";
        warning.append(" ", link);
      }
      form.prepend(warning);
      button.disabled = false;
    } finally {
      delete dialog.dataset.saving;
    }
  };
  document.addEventListener("click", async (event) => {
    const link = event.target.closest('a[href="/new"]');
    if (!link || event.metaKey || event.ctrlKey || event.shiftKey || !window.HTMLDialogElement) return;
    event.preventDefault();
    try {
      const html = await (await fetch("/new")).text();
      const dialog = windowed();
      delete dialog.dataset.go;
      if (!fill(dialog, html)) throw new Error("no page");
      dialog.showModal();
      (dialog.querySelector("input"))?.focus();
    } catch {
      location.href = "/new";
    }
  });
  // Project covers, made from parts. The server picks the project's world and palette (src/art.rs);
  // the project's name seeds the rest here, so the same project always gets the same cover.
  function brush(g) {
    const r = (x, y, a, b, col) => { g.fillStyle = col; g.fillRect(Math.round(x), Math.round(y), a, b); };
    const disc = (x, y, z, col) => {
      for (let j = -z; j <= z; j++) { const a = Math.round(Math.sqrt(z * z - j * j)); r(x - a, y + j, a * 2 + 1, 1, col); }
    };
    return { r, disc };
  }
  // mulberry32: a small seeded random number generator.
  function seeded(seed) {
    let a = seed >>> 0;
    const next = () => {
      a = (a + 0x6d2b79f5) | 0;
      let t = Math.imul(a ^ (a >>> 15), 1 | a);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
    const int = (n) => Math.floor(next() * n);
    return { int, pick: (xs) => xs[int(xs.length)], chance: (p) => next() < p, range: (a, b) => a + next() * (b - a) };
  }
  // Each world: its three ridges (far to near), what stands on the near one, and its skies.
  const WORLDS = {
    meadow: { lands: ["hills", "hills", "hills"], props: ["tree", "tree", "flower", "house", "fence"], sky: ["sun", "clouds", "clouds"] },
    peaks: { lands: ["peaks", "peaks", "hills"], props: ["pine", "pine", "house", "flag"], sky: ["sun", "moon", "clouds"] },
    desert: { lands: ["dunes", "mesas", "dunes"], props: ["cactus", "cactus", "rock", "pyramid"], sky: ["sun", "sun", "moon"] },
    city: { lands: ["hills", "city", "city"], props: ["tower", "antenna"], sky: ["moon", "planet", "none"] },
    sea: { lands: ["sea", "islands", "sea"], props: ["lighthouse", "boat", "palm"], sky: ["sun", "moon", "clouds"] },
    forest: { lands: ["canopy", "canopy", "hills"], props: ["pine", "pine", "mushroom", "fire"], sky: ["moon", "sun", "none"] },
    space: { lands: ["craters", "craters", "craters"], props: ["rocket", "dome", "crystal"], sky: ["planet", "moons", "planet"] },
    snow: { lands: ["peaks", "hills", "hills"], props: ["pine", "pine", "igloo"], sky: ["aurora", "moon", "sun"] },
  };
  const dim = (hex) => { const n = parseInt(hex.slice(1), 16); return ((n >> 16) * 0.3 + ((n >> 8) & 255) * 0.59 + (n & 255) * 0.11) / 255 < 0.45; };

  function cover(c) {
    const world = WORLDS[c.dataset.world] ? c.dataset.world : "meadow";
    const [top, low, far, mid, near, light] = (c.dataset.palette || "").split(" ").map((x) => "#" + x);
    const p = { world, W: WORLDS[world], k: { top, low, far, mid, near, light }, rng: seeded(hash(c.dataset.cover || "")) };
    p.dark = world === "space" || dim(top);
    const w = (c.width = 160), h = (c.height = 52);
    const g = c.getContext("2d");
    const s = { ...brush(g), w, h };
    const sky = g.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, top);
    sky.addColorStop(1, low);
    s.r(0, 0, w, h, sky);
    skyOf(p, s);
    const ridges = p.W.lands.map((land, j) => ridge(land, j, p.rng, w, h));
    ridges.forEach((ys, j) => land(p.W.lands[j], ys, j, p, s));
    standing(p, ridges[2], s);
    weather(p, s);
  }

  function skyOf(p, { r, disc, w, h }) {
    const { rng, k } = p;
    if (p.dark) {
      for (let i = 0; i < 50; i++) r(rng.int(w), rng.int(h * 0.7), 1, 1, rng.chance(0.3) ? "#ffffffcc" : "#ffffff66");
      for (let i = 0; i < 4; i++) { const x = rng.int(w), y = rng.int(h * 0.5); r(x - 1, y, 3, 1, k.light); r(x, y - 1, 1, 3, k.light); }
    }
    const feature = rng.pick(p.W.sky);
    const x = 20 + rng.int(120), y = 9 + rng.int(10);
    if (feature === "sun") { disc(x, y + 4, 9, k.light + "55"); disc(x, y + 4, 7, k.light); }
    if (feature === "moon") { disc(x, y, 7, k.light); disc(x - 3, y - 2, 6, k.top); }
    if (feature === "moons") { disc(x, y, 6, k.light); disc(x + 14, y + 5, 3, k.light + "bb"); }
    if (feature === "planet") {
      disc(x, y + 2, 7, k.light);
      for (let i = -13; i <= 13; i++) r(x + i, y + 2 + Math.round(i * 0.25), 1, 1, k.mid);
      disc(x - 2, y, 2, "#ffffff55");
    }
    if (feature === "aurora") {
      for (let b = 0; b < 3; b++) for (let i = 0; i < w; i++) {
        r(i, 8 + b * 5 + Math.sin(i * 0.07 + b * 2) * 4 + Math.sin(i * 0.19) * 1.5, 1, 3, ["#7dffb355", "#78ecfd44", "#c9a7ff40"][b]);
      }
    }
    if (feature === "clouds" || (!p.dark && rng.chance(0.5))) {
      for (let i = 0; i < 3; i++) {
        const cx = rng.int(w), cy = 6 + rng.int(14), n = 10 + rng.int(14);
        r(cx, cy, n, 2, "#ffffff88"); r(cx + 3, cy - 2, n - 7, 2, "#ffffff88"); r(cx + 6, cy - 3, 4, 1, "#ffffff66");
      }
    }
  }

  // A ridge: the land's top edge, a y for each x. j is 0 (far) to 2 (near).
  function ridge(kind, j, rng, w, h) {
    const base = h * (0.56 + j * 0.15), ys = new Array(w).fill(base);
    const f1 = rng.range(0.04, 0.09), f2 = rng.range(0.12, 0.22), p1 = rng.range(0, 7), p2 = rng.range(0, 7);
    const wave = (x, a) => base + Math.sin(x * f1 + p1) * a + Math.sin(x * f2 + p2) * (a * 0.35);
    for (let x = 0; x < w; x++) {
      if (kind === "hills" || kind === "canopy") ys[x] = wave(x, 4 + j);
      if (kind === "craters") ys[x] = base + Math.sin(x * f1 + p1) * 2;
      if (kind === "dunes") { const t = (x * f1 + p1) % (Math.PI * 2); ys[x] = base + (t < 4.4 ? -Math.sin(t * 0.71) : Math.sin((t - 4.4) * 1.7)) * (5 - j); }
    }
    if (kind === "peaks") peaks(ys, base, j, rng, w);
    if (kind === "mesas" || kind === "city") blocks(ys, base, j, rng, w, kind);
    if (kind === "islands") {
      ys.fill(h + 1);
      for (let n = 0; n < 2; n++) {
        const cx = 15 + rng.int(130), half = 8 + rng.int(14), top = base - 4 - rng.int(6);
        for (let x = Math.max(0, cx - half); x <= Math.min(w - 1, cx + half); x++) ys[x] = Math.min(ys[x], top + Math.pow((x - cx) / half, 2) * (base - top + 2));
      }
    }
    return ys;
  }
  function peaks(ys, base, j, rng, w) {
    const pts = [];
    // Up to a point past the right edge, so that every x lies between two.
    for (let x = -10; x < w + 20 || pts.at(-1)[0] < w; x += 12 + rng.int(14)) pts.push([x, base - rng.range(4, 18 - j * 4)]);
    for (let x = 0; x < w; x++) {
      const i = pts.findIndex((q) => q[0] > x), [x0, y0] = pts[i - 1], [x1, y1] = pts[i];
      const t = (x - x0) / (x1 - x0), top = Math.min(y0, y1) - (x1 - x0) * 0.35;
      ys[x] = t < 0.5 ? y0 + (top - y0) * (t * 2) : top + (y1 - top) * ((t - 0.5) * 2);
    }
  }
  function blocks(ys, base, j, rng, w, kind) {
    let x = 0;
    while (x < w) {
      const n = kind === "city" ? 5 + rng.int(9) : 10 + rng.int(24);
      const top = kind === "city" ? base - (j === 1 ? 6 + rng.int(16) : 2 + rng.int(9)) : base - (rng.chance(0.5) ? rng.range(6, 13) : 0);
      for (let i = 0; i < n && x < w; i++, x++) ys[x] = kind === "mesas" && (i < 2 || i > n - 3) ? base - (base - top) * 0.5 : top;
      if (kind === "city" && rng.chance(0.3)) x += 1 + rng.int(3);
    }
  }

  function land(kind, ys, j, p, { r, w, h }) {
    const { k, rng } = p, col = [k.far, k.mid, k.near][j];
    for (let x = 0; x < w; x++) if (ys[x] <= h) r(x, ys[x], 1, h, col);
    if (kind === "sea") for (let i = 0; i < 26; i++) r(rng.int(w), ys[0] + 2 + rng.int(h - ys[0]), 2 + rng.int(6), 1, k.light + "66");
    if (kind === "canopy") {
      for (let x = 0; x < w; x += 4 + rng.int(3)) {
        const z = 2 + rng.int(3);
        for (let b = -z; b <= z; b++) r(x + b, ys[x] - Math.round(Math.sqrt(z * z - b * b)), 1, z, col);
      }
    }
    if (kind === "peaks" && j === 0 && (p.world === "snow" || p.world === "peaks")) {
      const line = Math.min(...ys) + 5;
      for (let x = 0; x < w; x++) if (ys[x] < line) r(x, ys[x], 1, line - ys[x] + (x % 3 === 0 ? 1 : 0), k.light);
    }
    if (kind === "city" && j > 0) {
      for (let x = 0; x < w; x += 2) for (let y = Math.ceil(ys[x]) + 2; y < h - 2; y += 3) if (rng.chance(j === 1 ? 0.12 : 0.18)) r(x, y, 1, 1, k.light);
    }
    if (kind === "craters") {
      for (let n = 0; n < 4; n++) {
        const cx = rng.int(w), z = 3 + rng.int(5);
        r(cx - z, ys[cx] + 2 + j, z * 2, 1, k.light + "33"); r(cx - z + 1, ys[cx] + 3 + j, z * 2 - 2, 1, "#00000033");
      }
    }
  }

  // What stands on the near ridge: drawn in the near colour, lit in the light one.
  const PROPS = {
    tree: (x, y, s) => { s.r(x, y - 4, 2, 5, s.k.near); s.disc(x + 1, y - 7, 4, s.k.near); s.r(x - 1, y - 9, 1, 1, s.k.light); },
    pine: (x, y, s) => {
      s.r(x, y - 3, 1, 4, s.k.near);
      for (let b = 0; b < 9; b++) s.r(x - (b >> 1), y - 12 + b, 1 + 2 * (b >> 1), 1, s.k.near);
      if (s.world === "snow") s.r(x - 1, y - 12, 3, 1, s.k.light);
    },
    flower: (x, y, s) => { s.r(x, y - 3, 1, 3, s.k.near); s.r(x - 1, y - 4, 3, 1, s.k.light); s.r(x, y - 5, 1, 3, s.k.light); },
    house: (x, y, s) => {
      s.r(x - 4, y - 6, 9, 7, s.k.near);
      for (let b = 0; b < 5; b++) s.r(x - 5 + b, y - 7 - b, 11 - 2 * b, 1, s.k.near);
      s.r(x - 2, y - 4, 2, 2, s.k.light); s.r(x + 2, y - 3, 2, 4, s.k.mid);
    },
    fence: (x, y, s) => { for (let b = 0; b < 4; b++) s.r(x + b * 3, y - 4, 1, 4, s.k.near); s.r(x, y - 3, 10, 1, s.k.near); },
    flag: (x, y, s) => { s.r(x, y - 12, 1, 12, s.k.near); s.r(x + 1, y - 12, 5, 3, s.k.light); },
    cactus: (x, y, s) => {
      s.r(x, y - 10, 2, 10, s.k.near); s.r(x - 3, y - 7, 1, 4, s.k.near); s.r(x - 3, y - 4, 3, 1, s.k.near);
      s.r(x + 3, y - 8, 1, 4, s.k.near); s.r(x + 2, y - 5, 2, 1, s.k.near);
    },
    rock: (x, y, s) => { s.r(x - 3, y - 2, 7, 3, s.k.near); s.r(x - 2, y - 3, 4, 1, s.k.near); },
    pyramid: (x, y, s) => { for (let b = 0; b < 9; b++) s.r(x - b, y - 9 + b, 2 * b + 1, 1, b < 4 ? s.k.light : s.k.near); },
    tower: (x, y, s) => {
      const t = 14 + s.rng.int(10);
      s.r(x - 2, y - t, 5, t, s.k.near); s.r(x, y - t - 5, 1, 5, s.k.near); s.r(x, y - t - 6, 1, 1, "#ff6b6b");
      for (let b = 3; b < t - 2; b += 3) s.r(x - 1, y - t + b, 1, 1, s.k.light);
    },
    antenna: (x, y, s) => { s.r(x, y - 12, 1, 12, s.k.near); s.r(x - 3, y - 9, 7, 1, s.k.near); s.r(x, y - 13, 1, 1, s.k.light); },
    lighthouse: (x, y, s) => {
      for (let b = 0; b < 16; b++) s.r(x - 2 - (b >> 3), y - 16 + b, 5 + 2 * (b >> 3), 1, b % 6 < 2 ? s.k.light : s.k.near);
      s.r(x - 1, y - 19, 3, 3, s.k.light);
      for (let b = 1; b < 18; b++) s.r(x + 2 + b, y - 18 - Math.round(b * 0.15), 1, 1 + Math.round(b * 0.25), s.k.light + "44");
    },
    boat: (x, y, s) => {
      s.r(x - 6, y - 2, 13, 2, s.k.near); s.r(x - 5, y, 11, 1, s.k.near); s.r(x, y - 11, 1, 9, s.k.near);
      for (let b = 0; b < 8; b++) s.r(x + 1, y - 11 + b, 1 + (b >> 1), 1, s.k.light);
    },
    palm: (x, y, s) => {
      for (let b = 0; b < 10; b++) s.r(x + (b >> 2), y - b, 2, 1, s.k.near);
      for (let b = 1; b < 6; b++) { s.r(x + 2 - b, y - 10 + (b >> 1), 1, 1, s.k.near); s.r(x + 2 + b, y - 10 + (b >> 1), 1, 1, s.k.near); s.r(x + 2 - (b >> 1), y - 11, 1, 1, s.k.near); }
    },
    mushroom: (x, y, s) => {
      s.r(x, y - 3, 2, 3, s.k.light);
      for (let b = 0; b < 3; b++) s.r(x - 2 + b, y - 6 + b, 6 - 2 * b, 1, "#e05a5a");
      s.r(x - 3, y - 4, 8, 1, "#e05a5a"); s.r(x, y - 5, 1, 1, "#ffffff");
    },
    fire: (x, y, s) => {
      s.r(x - 3, y - 1, 7, 1, s.k.near); s.r(x - 1, y - 4, 3, 3, "#ff8a3d"); s.r(x, y - 6, 1, 2, "#ffd166");
      for (let b = 1; b < 4; b++) s.r(x + s.rng.int(5) - 2, y - 6 - b * 3, 1, 1, "#ffd16699");
    },
    rocket: (x, y, s) => {
      s.r(x - 1, y - 14, 3, 11, s.k.light); s.r(x, y - 16, 1, 2, s.k.light); s.r(x - 3, y - 5, 2, 4, s.k.near);
      s.r(x + 2, y - 5, 2, 4, s.k.near); s.r(x, y - 11, 1, 2, s.k.near); s.r(x - 1, y - 3, 3, 2, "#ff8a3d");
    },
    dome: (x, y, s) => { for (let b = 0; b < 6; b++) { const a = Math.round(Math.sqrt(36 - b * b)); s.r(x - a, y - b - 1, 2 * a + 1, 1, s.k.near); } s.r(x - 1, y - 4, 3, 2, s.k.light); },
    crystal: (x, y, s) => {
      for (let b = 0; b < 6; b++) { const a = Math.round(Math.min(b, 5 - b) / 1.5); s.r(x - a, y - 6 + b, 1 + 2 * a, 1, s.k.light); }
      s.r(x + 3, y - 3, 1, 3, s.k.light + "aa");
    },
    igloo: (x, y, s) => {
      for (let b = 0; b < 6; b++) { const a = Math.round(Math.sqrt(36 - b * b)) + 1; s.r(x - a, y - b - 1, 2 * a + 1, 1, s.k.light); }
      s.r(x - 1, y - 3, 3, 3, s.k.near); s.r(x - 4, y - 4, 9, 1, s.k.mid + "88");
    },
  };
  function standing(p, ys, { r, disc, w }) {
    const s = { r, disc, k: p.k, rng: p.rng, world: p.world };
    let x = 8 + p.rng.int(14);
    for (let i = 3 + p.rng.int(4); i > 0 && x < w - 6; i--) {
      const what = p.rng.pick(p.W.props);
      const near = ys.slice(Math.max(0, x - 2), x + 3).filter((v) => v < 60);
      const y = Math.round(what === "boat" || what === "lighthouse" ? Math.min(...near) : ys[x]);
      if (y < 60) PROPS[what](x, y, s);
      x += 18 + p.rng.int(28);
    }
  }

  function weather(p, { r, w, h }) {
    const { rng, k } = p;
    if (p.world === "snow") for (let i = 0; i < 40; i++) r(rng.int(w), rng.int(h), 1, 1, "#ffffffcc");
    if (p.world === "forest" && p.dark) for (let i = 0; i < 12; i++) r(rng.int(w), h * 0.55 + rng.int(h * 0.4), 1, 1, "#fff59d");
    if (!p.dark && rng.chance(0.5)) {
      for (let i = 0; i < 3; i++) { const x = rng.int(w), y = 6 + rng.int(14); r(x, y, 1, 1, k.near); r(x - 1, y - 1, 1, 1, k.near); r(x + 1, y - 1, 1, 1, k.near); }
    }
  }
  document.querySelectorAll("canvas[data-cover]").forEach(cover);
})();
