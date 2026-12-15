// OpenHerd: the little sheep in the header grazes when you point at it. Grass comes up, it grabs a
// tuft, lifts its head with the tuft in its mouth, chews, swallows and blinks happily. Once each time
// it's pointed at; then it's the logo again, exactly as it was.
(() => {
  "use strict";
  const svg = document.querySelector(".brand .sheep");
  if (!svg || matchMedia("(prefers-reduced-motion: reduce)").matches) return;

  // The logo, pixel by pixel (W wool, F face and legs), as in sheep.html.
  const ROWS = [
    "................",
    "................",
    ".....WWW..WWW...",
    "....WWWWWWWWWW..",
    "..WWWWWWWWWWWW..",
    ".WWWWWWWWWFWWFF.",
    ".WWWWWWFFFFFFFFF",
    ".WWWWWWFFFFWFFWF",
    "WWWWWWWWWFFWFFWF",
    "WWWWWWWWWFFFFFFF",
    ".WWWWWWWWWFFFFF.",
    ".WWWWWWWWWWW....",
    "..WWWWWWWWWF....",
    "...FF.....FF....",
    "...FF.....FF....",
    "................",
  ];
  const COLOR = { W: "#fffaf0", F: "#49458d", g: "#1f8a4c", G: "#2fbf62", T: "#7ee89b" };
  const EYES = ["11,7", "14,7", "11,8", "14,8"];
  const isHead = (x, y, c) => y >= 5 && y <= 10 && x >= 7 &&
    (c === "F" || EYES.includes(`${x},${y}`) || (y === 5 && (x === 11 || x === 12)));
  const PARTS = { head: [], body: [] };
  ROWS.forEach((row, y) => [...row].forEach((c, x) => {
    if (c !== ".") PARTS[isHead(x, y, c) ? "head" : "body"].push([x, y, c]);
  }));
  const BLADES = [12, 13, 14, 15]; // where the grass grows, in front of the sheep
  const TALL = [3, 2, 4, 2];
  const TICK_MS = 120;
  const LAST = 26;

  // One frame: how far the head is down (dy), the grass, the tuft in its mouth, the jaw, the blink.
  const frame = (s) => {
    const px = new Map();
    const put = (x, y, c) => { if (x >= 0 && x < 16 && y >= 0 && y < 16) px.set(`${x},${y}`, c); };
    for (const [x, y, c] of PARTS.body) put(x, y, c);
    // Where the head was stays wool, so a lowered head looks tucked under the fleece, not fallen off.
    if (s.dy) for (const [x, y] of PARTS.head) put(x, y, "W");
    for (const [x, y, c] of PARTS.head) {
      if (s.jaw && y === 10 && x === 14) continue; // mouth open while chewing
      put(x, y + s.dy, s.blink && y === 7 && EYES.includes(`${x},${y}`) ? "F" : c);
    }
    BLADES.forEach((x, i) => {
      for (let j = 0; j < s.grass[i]; j++) put(x, 14 - j, j === s.grass[i] - 1 ? "T" : j === 0 ? "g" : "G");
    });
    if (s.mouth) { // the tuft hangs from its mouth and bobs as it chews
      const y = 11 + s.dy + (s.jaw ? 1 : 0);
      put(15, y, "G");
      if (s.mouth > 1) { put(14, y, "G"); put(13, y + 1, "T"); put(15, y + 1, "T"); }
    }
    return px;
  };

  const paint = (px) => {
    const runs = {};
    for (const [key, c] of px) {
      const [x, y] = key.split(",");
      (runs[c] ||= []).push(`M${x} ${y}h1v1h-1z`);
    }
    svg.replaceChildren(...Object.keys(COLOR).map((c) => {
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("fill", COLOR[c]);
      path.setAttribute("d", (runs[c] || []).join(""));
      return path;
    }));
  };

  const toward = (v, goal) => v + Math.sign(goal - v);
  // Tick t of the story: which ticks each step runs on, and what it does.
  const step = (s, t) => {
    const plan = [
      [0, 5, () => { s.grass = s.grass.map((h, i) => (t > i ? toward(h, TALL[i]) : h)); if (t > 2) s.dy = toward(s.dy, 3); }],
      [6, 6, () => { s.grass = [3, 0, 1, 2]; s.mouth = 2; }],
      [7, 9, () => { s.dy = toward(s.dy, 0); }],
      [10, 19, () => { s.jaw = t % 2 === 0; if (t === 15) s.mouth = 1; }],
      [20, 20, () => { s.jaw = false; s.mouth = 0; }],
      [21, 22, () => { s.blink = true; }],
      [23, LAST, () => { s.blink = false; s.grass = s.grass.map((h) => toward(h, 0)); }],
    ];
    for (const [from, to, run] of plan) if (t >= from && t <= to) run();
  };

  const logo = [...svg.childNodes].map((node) => node.cloneNode(true));
  let timer = 0;
  const graze = () => {
    if (timer) return;
    const s = { dy: 0, grass: [0, 0, 0, 0], mouth: 0, jaw: false, blink: false };
    let t = 0;
    timer = setInterval(() => {
      if (t > LAST) {
        clearInterval(timer);
        timer = 0;
        svg.replaceChildren(...logo.map((node) => node.cloneNode(true)));
        return;
      }
      step(s, t++);
      paint(frame(s));
    }, TICK_MS);
  };
  const brand = svg.closest(".brand");
  brand.addEventListener("pointerenter", (e) => { if (e.pointerType !== "touch") graze(); });
  brand.addEventListener("focus", () => { if (brand.matches(":focus-visible")) graze(); });
})();
