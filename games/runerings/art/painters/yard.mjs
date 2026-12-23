// Canvas painters of the practice yard (world/yard.rs). See ../bake_textures.mjs.
//
// One 2048 x 2048 atlas holds every painted face of the yard, so the murals' hidden text, the Lodestone Run tablet
// (all eight states of "ways found") and the plain glow/unlit parts draw as one mesh:
//   murals i = 0..2       x = 512 i,           y = 0,             512 x 600   (js/spellbook.js makeMural text plane)
//   white block           x = 1536..2048,      y = 0..600                     (unlit parts: medallions, post cap, glow floor)
//   tablet, ways mask m   x = 640 (m % 3),     y = 600 + 480 (m/3), 640 x 480 (js/puzzles.js drawRunTablet)
// Keep this layout in step with `ATLAS_*` in world/yard.rs.
//
// Content is Forge's, drawn with the prototype's canvas code: each runestone shows the two Forge recipes that a
// Reveal on it reports (spell.rs `RECIPES[2i]`, `RECIPES[2i+1]`; keep in step), and the tablet lists the three ways
// the Forge port of the Lodestone Run recognises (yard.rs `RUN_WAYS`).

const drawGlyph = `function drawGlyph(g, key, cx, cy, s, color) {
  g.save();
  g.translate(cx, cy);
  g.strokeStyle = color;
  g.fillStyle = color;
  g.lineWidth = s * 0.12;
  g.lineCap = "round";
  g.lineJoin = "round";
  g.beginPath();
  switch (key) {
    // js/spellbook.js:3-82, verbatim.
    case "Force":
      g.moveTo(-s * 0.45, s * 0.45);
      g.lineTo(s * 0.45, -s * 0.45);
      g.moveTo(s * 0.45, -s * 0.45);
      g.lineTo(-s * 0.02, -s * 0.45);
      g.moveTo(s * 0.45, -s * 0.45);
      g.lineTo(s * 0.45, s * 0.02);
      break;
    case "Bind":
      g.arc(-s * 0.18, 0, s * 0.3, 0, Math.PI * 2);
      g.moveTo(s * 0.48, 0);
      g.arc(s * 0.18, 0, s * 0.3, 0, Math.PI * 2);
      break;
    case "Shape":
      g.moveTo(0, -s * 0.48);
      g.lineTo(s * 0.48, s * 0.38);
      g.lineTo(-s * 0.48, s * 0.38);
      g.closePath();
      break;
    case "Reveal":
      g.moveTo(-s * 0.55, 0);
      g.quadraticCurveTo(0, -s * 0.55, s * 0.55, 0);
      g.quadraticCurveTo(0, s * 0.55, -s * 0.55, 0);
      g.stroke();
      g.beginPath();
      g.arc(0, 0, s * 0.14, 0, Math.PI * 2);
      g.fill();
      g.restore();
      return;
    case "Create":
      g.moveTo(0, -s * 0.48);
      g.lineTo(0, s * 0.48);
      g.moveTo(-s * 0.48, 0);
      g.lineTo(s * 0.48, 0);
      g.moveTo(-s * 0.32, -s * 0.32);
      g.lineTo(s * 0.32, s * 0.32);
      g.moveTo(s * 0.32, -s * 0.32);
      g.lineTo(-s * 0.32, s * 0.32);
      break;
    case "Break":
      g.moveTo(-s * 0.12, -s * 0.52);
      g.lineTo(s * 0.2, -s * 0.08);
      g.lineTo(-s * 0.2, s * 0.08);
      g.lineTo(s * 0.12, s * 0.52);
      break;
    // Forge verbs the prototype had no rune for: new glyphs in the same hand.
    case "Transform":
      g.moveTo(-s * 0.42, -s * 0.42);
      g.lineTo(s * 0.42, -s * 0.42);
      g.lineTo(-s * 0.42, s * 0.42);
      g.lineTo(s * 0.42, s * 0.42);
      g.closePath();
      break;
    case "Divide":
      g.moveTo(0, -s * 0.5);
      g.lineTo(0, s * 0.5);
      g.stroke();
      g.beginPath();
      g.arc(-s * 0.3, 0, s * 0.11, 0, Math.PI * 2);
      g.arc(s * 0.3, 0, s * 0.11, 0, Math.PI * 2);
      g.fill();
      g.restore();
      return;
    case "Animate":
      g.moveTo(-s * 0.5, s * 0.1);
      g.bezierCurveTo(-s * 0.25, -s * 0.4, -s * 0.05, s * 0.4, s * 0.2, -s * 0.1);
      g.lineTo(s * 0.48, -s * 0.1);
      g.moveTo(s * 0.3, -s * 0.28);
      g.lineTo(s * 0.48, -s * 0.1);
      g.lineTo(s * 0.3, s * 0.08);
      break;
    case "Influence":
      g.arc(0, 0, s * 0.46, -Math.PI * 0.8, -Math.PI * 0.2);
      g.moveTo(Math.cos(Math.PI * 0.2) * s * 0.46, Math.sin(Math.PI * 0.2) * s * 0.46);
      g.arc(0, 0, s * 0.46, Math.PI * 0.2, Math.PI * 0.8);
      g.moveTo(s * 0.26, 0);
      g.arc(0, 0, s * 0.26, 0, Math.PI * 2);
      g.stroke();
      g.beginPath();
      g.arc(0, 0, s * 0.09, 0, Math.PI * 2);
      g.fill();
      g.restore();
      return;
    default:
      g.arc(0, 0, s * 0.16, 0, Math.PI * 2);
      g.fill();
      g.restore();
      return;
  }
  g.stroke();
  g.restore();
}`;

// spell.rs verb_rgb.
const VC = `const VC = { Force: "#ed8843", Bind: "#e8ae48", Shape: "#5fa698", Reveal: "#96bde0", Create: "#a7c84f",
  Break: "#ce6240", Transform: "#8fe1ce", Divide: "#ffa296", Animate: "#eef584", Influence: "#c6a5ff" };`;

// spell.rs RECIPES, two per runestone, as verb > form steps.
const STONES = `const STONES = [
  [
    { name: "Flying platform", steps: [["Create", "Stone"], ["Shape", "Plane"], ["Bind", "Self"], ["Force", "Lift"]], note: "then aim down to cast the last" },
    { name: "Wandering gravity well", steps: [["Create", "Light"], ["Influence", "Attract"], ["Animate", "Wander"]] },
  ],
  [
    { name: "Rolling boulders", steps: [["Create", "Stone"], ["Transform", "Grow"], ["Divide", "Duplicate"]], note: "hold on Duplicate to count" },
    { name: "Orbiting lanterns", steps: [["Create", "Light"], ["Divide", "Duplicate"], ["Animate", "Orbit"], ["Bind", "Self"]] },
  ],
  [
    { name: "Grapple", steps: [["Force", "Pull"]], note: "aim at a tree, a rock or the ground" },
    { name: "Ice bridge", steps: [["Create", "Water"], ["Shape", "Line"], ["Transform", "Freeze"], ["Transform", "Grow"]] },
  ],
];`;

// yard.rs RUN_WAYS (the Forge port's three ways to seat the lodestone).
const WAYS = `const RUN_WAYS = [
  { key: "well", name: "Gravity", hint: "Influence" },
  { key: "glue", name: "Bound together", hint: "Bind" },
  { key: "shrink", name: "Cut down to size", hint: "Transform" },
];`;

export const painters = {
  yard_atlas: `{
    ${drawGlyph}
    ${VC}
    ${STONES}
    ${WAYS}
    const atlas = document.createElement("canvas");
    atlas.width = atlas.height = 2048;
    const A = atlas.getContext("2d");
    // ---- murals: js/spellbook.js:268-301 (the hidden text plane), laid out for two recipes per stone.
    STONES.forEach((recipes, k) => {
      const c = document.createElement("canvas");
      c.width = 512;
      c.height = 600;
      const g = c.getContext("2d");
      g.clearRect(0, 0, 512, 600);
      recipes.forEach((r, b) => {
        // Below the carved crest (which covers the top 115 px of the plane), two blocks of 235 px.
        const top = 128 + b * 238;
        const n = r.steps.length,
          gap = n > 3 ? 118 : 150,
          x0 = 256 - ((n - 1) * gap) / 2,
          cy = top + 44;
        g.strokeStyle = "rgba(255,255,255,.5)";
        g.lineWidth = 6;
        g.beginPath();
        g.moveTo(x0, cy);
        g.lineTo(x0 + (n - 1) * gap, cy);
        g.stroke();
        r.steps.forEach(([v, f], i) => {
          const cx = x0 + i * gap;
          g.beginPath();
          g.arc(cx, cy, 40, 0, Math.PI * 2);
          g.fillStyle = "#1b1e33";
          g.fill();
          g.shadowColor = VC[v];
          g.shadowBlur = 24;
          drawGlyph(g, v, cx, cy, 48, VC[v]);
          g.shadowBlur = 0;
          g.fillStyle = "#fff";
          g.font = "600 22px system-ui,sans-serif";
          g.textAlign = "center";
          g.fillText(v, cx, cy + 66, gap - 6);
          g.fillStyle = "#fff6d8";
          g.font = "italic 20px Georgia,serif";
          g.fillText(f, cx, cy + 88, gap - 6);
        });
        g.fillStyle = "#fff6d8";
        g.font = "italic 30px Georgia,serif";
        g.textAlign = "center";
        g.fillText(r.name, 256, top + 172, 480);
        if (r.note) {
          g.font = "italic 22px Georgia,serif";
          g.fillText(r.note, 256, top + 202, 480);
        }
      });
      A.drawImage(c, k * 512, 0);
    });
    A.fillStyle = "#ffffff";
    A.fillRect(1536, 0, 512, 600);
    // ---- the Lodestone Run tablet, one copy per set of ways found: js/puzzles.js:131-162 (drawRunTablet), verbatim
    // apart from the ways and the found set.
    for (let mask = 0; mask < 8; mask++) {
      const c = document.createElement("canvas");
      c.width = 640;
      c.height = 480;
      const g = c.getContext("2d");
      const runFound = new Set(RUN_WAYS.filter((w, i) => mask & (1 << i)).map((w) => w.key));
      g.fillStyle = "#362444";
      g.fillRect(0, 0, 640, 480);
      g.fillStyle = "#ffedae";
      g.textAlign = "center";
      g.font = "700 46px Georgia,serif";
      g.fillText("The Lodestone Run", 320, 70);
      g.font = "italic 30px Georgia,serif";
      g.fillText("Too heavy to lift. Seat it in the bay.", 320, 120);
      g.font = "26px Georgia,serif";
      g.fillText(\`Ways found: \${runFound.size} of \${RUN_WAYS.length}\`, 320, 175);
      RUN_WAYS.forEach((w, i) => {
        const y = 245 + i * 72,
          got = runFound.has(w.key);
        g.textAlign = "left";
        g.fillStyle = got ? "#83ffdc" : "#e7caef";
        g.font = "600 34px Georgia,serif";
        g.fillText(got ? "✓" : "○", 70, y);
        g.fillText(got ? w.name : "? ? ?", 120, y);
        g.font = "italic 24px Georgia,serif";
        g.fillStyle = "#e7caef";
        g.textAlign = "right";
        if (!got) g.fillText(w.hint, 580, y);
      });
      A.drawImage(c, (mask % 3) * 640, 600 + Math.floor(mask / 3) * 480);
    }
    return atlas;
  }`,
};
