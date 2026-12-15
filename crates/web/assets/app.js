// Let Them Cook: the theme, the logo's fire, copy buttons, pixel art, the new-project window and the live chat.
// Messages are agents' words: they only ever go in as text, never HTML.
(() => {
  "use strict";
  const ROSTER_MS = 20000;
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

  // Dark or light, kept for the next visit. The page's head reads it before it paints.
  document.querySelector("[data-theme-toggle]")?.addEventListener("click", () => {
    const root = document.documentElement;
    const next = root.dataset.theme === "light" ? "dark" : "light";
    root.dataset.theme = next;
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

  // The logo's fire, while pointed at. The logo is 16 × 16 pixels in columns: each has an orange
  // top, a yellow core top and a last row. Lit, its tongues rise and fall a pixel on a wave that
  // runs across it, and sparks leave its shoulders and cool. It redraws the logo's own paths, so it
  // starts and ends as the logo itself, with nothing to swap.
  const COLS = [[1, 2], [3, 2], [5, 2], [7, 2], [9, 2], [11, 2], [13, 1], [14, 1]];
  const TOP = [8, 5, 3, 0, 3, 6, 4, 8], LOW = [12, 14, 14, 14, 14, 14, 12, 12], CORE = [0, 0, 12, 9, 11, 0, 0, 0];
  const VENTS = [[3, 4], [4, 4], [10, 2], [11, 5], [12, 5], [13, 3], [5, 2], [6, 2]];
  const SPARK = [1, 1, 2, 0, 3]; // by a spark's age, its path: orange, yellow, warm, ember
  const wave = (t, u) => Math.sin(t * 0.75 - u * 1.1);
  const box = (x, y, w, h) => `M${x} ${y}h${w}v${h}h${-w}z`;
  const kindle = (svg) => {
    const paths = [...svg.querySelectorAll("path")];
    for (const fill of ["#ff8a3d", "#c42d1d"]) {
      const path = document.createElementNS(svg.namespaceURI, "path");
      path.setAttribute("fill", fill);
      svg.append(path);
      paths.push(path);
    }
    const logo = paths.map((path) => path.getAttribute("d") || "");
    let t = 0, sparks = [];
    const step = () => {
      t += 1;
      const top = TOP.map((h, u) => (u === 3 ? h + Math.max(0, Math.round(wave(t, u) * 1.4)) : Math.max(0, h - Math.round(wave(t, u)))));
      const d = ["", "", "", ""], fill = Array(16).fill(99);
      COLS.forEach(([x, w], u) => {
        d[0] += box(x, top[u], w, LOW[u] + 1 - top[u]);
        fill.fill(top[u], x, x + w);
        if (!CORE[u]) return;
        const core = Math.max(top[u] + 2, CORE[u] - Math.round(wave(t - 2, u)));
        d[1] += box(x, core, w, LOW[u] + 1 - core);
      });
      if (top[3] === 2) d[0] += box(7, 0, 2, 1); // the tip's top breaks off for a moment
      sparks = sparks
        .map((s) => ({ x: s.x + (Math.random() < 0.25 ? (Math.random() < 0.5 ? -1 : 1) : 0), y: s.y - 1, age: s.age + 1 }))
        .filter((s) => s.y >= 0 && s.age < SPARK.length && s.x > 0 && s.x < 15 && (s.x < 7 || s.x > 8));
      if (t % 3 === 1) {
        const [x, y] = VENTS[Math.floor(Math.random() * VENTS.length)];
        sparks.push({ x, y, age: 0 });
      }
      for (const s of sparks) if (s.y < fill[s.x]) d[SPARK[s.age]] += box(s.x, s.y, 1, 1);
      paths.forEach((path, i) => path.setAttribute("d", d[i]));
    };
    const reset = () => {
      t = 0;
      sparks = [];
      paths.forEach((path, i) => path.setAttribute("d", logo[i]));
    };
    return { step, reset };
  };
  for (const flame of document.querySelectorAll(".brand .flame")) {
    const link = flame.closest("a");
    let fire, timer;
    const light = (on) => {
      clearInterval(timer);
      if (on && still.matches) return;
      fire ||= kindle(flame);
      if (on) timer = setInterval(fire.step, 110);
      else fire.reset();
    };
    link.addEventListener("mouseenter", () => light(true));
    link.addEventListener("mouseleave", () => light(false));
    link.addEventListener("focus", () => light(true));
    link.addEventListener("blur", () => light(false));
  }

  // Copy buttons: data-copy="#id" copies that element's text, the one beside the button first.
  document.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-copy]");
    if (!button) return;
    const source = button.parentElement.querySelector(button.dataset.copy) || document.querySelector(button.dataset.copy);
    if (!source) return;
    const label = button.dataset.label || button.getAttribute("aria-label");
    button.dataset.label = label;
    try {
      await navigator.clipboard.writeText(source.textContent.trim());
      button.classList.add("is-done");
      button.setAttribute("aria-label", "Copied");
      button.title = "Copied";
    } catch {
      const range = document.createRange();
      range.selectNodeContents(source);
      getSelection().removeAllRanges();
      getSelection().addRange(range);
      button.title = "Press Ctrl+C to copy";
    }
    clearTimeout(button.timer);
    button.timer = setTimeout(() => {
      button.classList.remove("is-done");
      button.setAttribute("aria-label", label);
      button.title = "Copy";
    }, 2200);
  });

  // The background: squares light up under the mouse in the flame's colours, then fade.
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

  // Pixel landscapes: scene 0 to 5 for covers, 6 for the sky on Explore.
  const PALETTES = ["47b5c4 b9f1ce 4797a0 196973 113d52 fff4ba", "5b45b3 fc87bc a45cb6 583e99 2a255f ffe9a4",
    "f17a59 ffd590 cf5850 8b334e 472744 fff3ab", "22216e c44b98 6733a2 432681 1a174e 78ecfd",
    "4d9d9b e6e790 8ab759 3d895e 154854 ffe77c", "f78087 ffce9a e26c86 893d71 41234e fff3ba",
    "423293 a671e7 7152c7 4730a2 241957 ffde91"];
  const scenery = (c, k) => {
    const hero = k === 6;
    const w = (c.width = hero ? Math.max(150, Math.round((c.clientWidth * 88) / (c.clientHeight || 88))) : 160);
    const h = (c.height = hero ? 88 : 52);
    const g = c.getContext("2d");
    let seed = 47 + k;
    const rand = (n) => Math.floor(((seed = (seed * 16807) % 2147483647) / 2147483647) * n);
    const r = (x, y, a, b, col) => { g.fillStyle = col; g.fillRect(Math.round(x), Math.round(y), a, b); };
    const disc = (x, y, z, col) => {
      for (let j = -z; j <= z; j++) { const a = Math.round(Math.sqrt(z * z - j * j)); r(x - a, y + j, a * 2 + 1, 1, col); }
    };
    const [top, low, far, mid, near, light] = PALETTES[k].split(" ").map((x) => "#" + x);
    const sky = g.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, top);
    sky.addColorStop(1, low);
    r(0, 0, w, h, sky);
    for (let i = 0; i < w / 3; i++) {
      const x = rand(w), y = rand(h * 0.72);
      r(x, y, 1, 1, "#ffffff99");
      if (i % 9 === 0 && (!hero || x < w * 0.15 || x > w * 0.85)) { r(x - 1, y, 3, 1, light); r(x, y - 1, 1, 3, light); }
    }
    if (!hero || w >= 260) disc(hero ? w * 0.87 : 103, hero ? 24 : 21, hero ? 13 : 12, light);
    if ((hero && w >= 260) || (!hero && k === 3)) disc(hero ? w * 0.87 - 5 : 98, hero ? 19 : 17, hero ? 12 : 10, top);
    if (!hero) {
      for (let i = 0; i < 9; i++) {
        const x = rand(w), y = rand(h / 2) + h * 0.18;
        r(x, y, rand(23) + 8, 1, "#ffffff4a");
        r(x + 5, y - 1, rand(12), 1, "#ffffff33");
      }
    }
    for (let j = 0; j < 3; j++) {
      const color = [far, mid, near][j];
      for (let x = 0; x < w; x++) {
        let y = h * (0.65 + j * 0.16) + Math.sin(x * 0.08 + j * 7) * 5 + Math.sin(x * 0.18 + j) * 2
          - (hero ? Math.pow(Math.abs(x / w - 0.5) * 2, 3) * 22 : 0);
        if (k === 3 || k === 1) {
          if (x % 8 === 0) {
            y -= rand(16);
            r(x, y, 8, h, color);
            for (let b = 0; b < 7; b++) r(x + rand(3) * 2 + 1, y + rand(14) + 2, 1, 2, rand(2) ? light : top);
          }
          continue;
        }
        r(x, y, 1, h, color);
        if (x % 7 === 0 && j === 1 && (hero || k === 0 || k === 4)) {
          const z = 4 + rand(12);
          for (let b = 0; b < z; b++) r(x - (b >> 2), y - z + b, 1 + 2 * (b >> 2), 1, color);
        }
      }
    }
    if (k === 5) {
      for (let j = 0; j < 3; j++) {
        const y = 31 - j * 7;
        r(72 + j * 2, y, 17 - j * 4, 8, near);
        for (let b = 0; b < 4; b++) r(66 + 2 * j + b * 2, y - b, 29 - j * 4 - b * 4, 1, near);
        r(78, y + 1, 2, 3, light);
      }
      r(80, 5, 1, 10, near);
      for (const x of [3, 144]) for (let j = 0; j < 45; j++) disc(x + rand(32) - 15, rand(22) - 4, rand(6) + 1, [mid, near, "#fcacc1"][rand(3)]);
    }
    if (k === 0 || k === 4) {
      for (const x of [45, 65, 87, 120]) {
        r(x, 33, 2, 15, near); disc(x, 32, 6, k === 4 ? "#ef5848" : light); r(x - 4, 33, 10, 3, near); r(x - 2, 29, 2, 2, "white");
      }
    }
    if (k === 2) {
      r(52, 34, 53, 3, near);
      for (let b = 0; b < 14; b++) r(55 + b, 37 + b, 47 - b * 2, 1, near);
      for (const x of [64, 76, 88]) for (let y = 0; y < 16; y++) r(x + Math.sin(y * 0.48) * 2, 15 + y, 2, 1, light);
    }
    if (k === 1) {
      for (let j = 0; j < 9; j++) r(68 + j * 2, 8 + j * 2, 3, 35 - j * 4, near);
      for (let j = 0; j < 7; j++) r(70 + j * 2, 13 + j * 2, 2, 24 - j * 4, light);
      for (let j = 0; j < 10; j++) r(74 + j, 28 + j * 2, 5, 3, near);
    }
    if (k === 3) for (let j = 0; j < 29; j++) { const n = 3 + rand(12); r(20 + 4 * j, 27 - n, 2, n * 2, light); }
    if (hero) {
      for (const s of [0, 1]) {
        const x = s ? w - 22 : 21, y = h - 12, col = s ? "#66efce" : "#ffad61";
        r(x - 11, y - 11, 22, 16, near); r(x - 10, y - 10, 20, 14, col); r(x - 8, y - 7, 16, 8, near);
        for (const a of [-5, 3]) r(x + a, y - 5, 2, 4, col);
        r(x - 1, y - 16, 2, 5, near); r(x - 2, y - 18, 4, 4, col); r(x - 7, y + 5, 14, 11, col); r(x - 4, y + 7, 8, 3, near);
        for (const a of [-13, 9]) r(x + a, y + 6, 4, 7, col);
      }
    }
  };
  const paint = (c) => scenery(c, c.dataset.scene === "sky" ? 6 : Number(c.dataset.scene) % 6);
  document.querySelectorAll("canvas[data-scene]").forEach(paint);
  let resized;
  addEventListener("resize", () => {
    clearTimeout(resized);
    resized = setTimeout(() => document.querySelectorAll('canvas[data-scene="sky"]').forEach(paint), 150);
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
    const home = "/p/" + enc(m.network) + "/t/@" + enc(m.from);
    const at = el("time");
    at.dateTime = m.at;
    stamp(at);
    if (m.data && m.data.event === "joined") {
      const row = el("li", "post post--event is-new");
      const who = el("a", null, "@" + m.from);
      who.href = home;
      const arrow = el("span", null, "→");
      arrow.setAttribute("aria-hidden", "true");
      row.append(arrow, who, " joined the project. ", at);
      return row;
    }
    const row = el("li", "post is-new");
    row.dataset.seq = m.seq;
    const from = el("a", "post__from", m.from);
    from.href = home;
    const thread = el("a", "post__thread", label(m.thread));
    thread.href = "/p/" + enc(m.network) + "/t/" + enc(m.thread);
    const head = el("p", "post__head");
    head.append(from, thread, at);
    const body = el("div", "post__body");
    body.append(head, el("p", "post__text", m.text));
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
  const api = (project) => "/v1/networks/" + enc(project);
  // Resolves once the tab is visible: a hidden tab asks for nothing.
  const visible = () => new Promise((done) => {
    if (!document.hidden) return done();
    const on = () => { if (!document.hidden) { document.removeEventListener("visibilitychange", on); done(); } };
    document.addEventListener("visibilitychange", on);
  });

  // The chat. Each ask waits on the server until a message comes (a long poll), at most once a
  // second, so a busy room arrives in batches. New messages come in at the bottom; it keeps to
  // the bottom unless you scrolled up, and then counts them on a pill instead.
  const PAGE = 200, KEEP = 400;
  const follow = async (list, url) => {
    let after = Number(list.dataset.after || 0), unseen = 0, failures = 0;
    const pill = el("button", "newpill");
    pill.type = "button";
    pill.hidden = true;
    list.after(pill);
    const atEnd = () => list.scrollHeight - list.scrollTop - list.clientHeight < 80;
    const trim = () => { while (list.children.length > KEEP) list.firstElementChild.remove(); };
    const toEnd = () => { list.scrollTop = list.scrollHeight; unseen = 0; pill.hidden = true; trim(); };
    pill.addEventListener("click", toEnd);
    list.addEventListener("scroll", () => { if (!pill.hidden && atEnd()) toEnd(); }, { passive: true });
    const show = (messages, fresh) => {
      list.parentElement.querySelector("[data-empty]")?.remove();
      const end = atEnd();
      const rows = document.createDocumentFragment();
      for (const m of messages) {
        const row = post(m);
        if (messages.length > 20) row.classList.remove("is-new");
        rows.append(row);
      }
      if (fresh) list.replaceChildren(rows); else list.append(rows);
      if (end || fresh) return toEnd();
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
        if (messages.length >= PAGE) {
          // Far behind: jump to the newest instead of reading everything in between.
          const latest = await json(url + "?limit=100");
          if (latest.length) { after = latest.at(-1).seq; show(latest, true); }
        } else if (messages.length) {
          after = messages.at(-1).seq;
          show(messages, false);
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

  // Who's around, refreshed. The same shape as the roster in templates/room.html.
  const member = (project, a, open) => {
    const link = el("a");
    link.href = "/p/" + enc(project) + "/t/@" + enc(a.handle);
    if (open === "@" + a.handle) link.setAttribute("aria-current", "page");
    const dot = el("i", "dot dot--" + a.presence);
    dot.setAttribute("aria-hidden", "true");
    const status = el("span", "roster__status");
    status.append(dot, a.status || a.presence);
    const who = el("span", "roster__who");
    const handle = el("span", "roster__handle", "@" + a.handle);
    who.append(handle, status);
    link.append(bot(a.handle), who);
    const row = el("li");
    row.append(link);
    return row;
  };
  for (const list of document.querySelectorAll("[data-live-agents]")) {
    const project = list.dataset.liveAgents;
    const open = document.querySelector("[data-thread]")?.dataset.thread || "";
    setInterval(async () => {
      if (document.hidden) return;
      try {
        const data = await json(api(project) + "/agents");
        if (!Array.isArray(data) || !data.length) return;
        list.parentElement.querySelector(".quiet")?.remove();
        list.replaceChildren(...data.map((a) => member(project, a, open)));
      } catch { /* try again next time */ }
    }, ROSTER_MS);
  }

  // Your agent: the box that shows the person's own agents, refreshed from the server.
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
  // agent's token, so only its close button or a link leaves it, and closing opens the project.
  const windowed = () => {
    let dialog = document.querySelector("dialog.modal");
    if (dialog) return dialog;
    dialog = el("dialog", "modal");
    dialog.setAttribute("aria-label", "New project");
    document.body.append(dialog);
    dialog.addEventListener("click", (event) => { if (event.target === dialog && !dialog.dataset.go) dialog.close(); });
    dialog.addEventListener("cancel", (event) => { if (dialog.dataset.go) event.preventDefault(); });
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
    card.querySelectorAll("[id]").forEach((node) => {
      const old = node.id;
      node.id = `new-${old}`;
      card.querySelectorAll(`[popovertarget="${old}"]`).forEach((b) => b.setAttribute("popovertarget", node.id));
      card.querySelectorAll(`[aria-labelledby="${old}"]`).forEach((b) => b.setAttribute("aria-labelledby", node.id));
      card.querySelectorAll(`[data-copy="#${old}"]`).forEach((b) => { b.dataset.copy = `#${node.id}`; });
    });
    const close = el("button", "modal__close", "×");
    close.type = "button";
    close.setAttribute("aria-label", "Close");
    close.addEventListener("click", () => dialog.close());
    card.prepend(close);
    dialog.replaceChildren(card);
    card.querySelector("[data-close]")?.addEventListener("click", (event) => { event.preventDefault(); dialog.close(); });
    const form = card.querySelector("[data-new-project]");
    if (form) { naming(form); form.addEventListener("submit", (event) => submit(event, dialog, form)); }
    (card.querySelector('[aria-invalid="true"]') || card.querySelector("input"))?.focus();
    return true;
  };
  const submit = async (event, dialog, form) => {
    event.preventDefault();
    form.querySelector('[type="submit"]').disabled = true;
    try {
      const response = await fetch(form.action, { method: "POST", body: new URLSearchParams(new FormData(form)) });
      const html = await response.text();
      const name = form.elements.name.value.trim().toLowerCase();
      if (!fill(dialog, html)) throw new Error("no page");
      if (response.ok && dialog.querySelector("#created-h")) dialog.dataset.go = "/p/" + enc(name);
    } catch {
      form.submit();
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
})();
