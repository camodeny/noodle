// Canvas painters of Windseed Ridge (world/ridge.rs). See ../bake_textures.mjs.
//
// js/ridge.js paints every canvas with its own seeded generator `roll` (LCG, seed 417), shared with the layout, so
// each canvas starts from the generator state the prototype had when it reached that `paint()` call. Those states
// were read from the running prototype (LOWEND on, as on the headset) and match world/ridge.rs, which replays the
// same sequence: grain 417, fluff 3458505681, leaves 2483321363, grass 2713568851, poppy 1892593400,
// daisy 1903669556. The drawing code below is verbatim from js/ridge.js.

const prelude = (seed) => `
  const { sin, cos, PI } = Math;
  let seed = ${seed};
  function roll(a = 0, b = 1) {
    seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
    return a + ((b - a) * seed) / 4294967296;
  }
  function paint(size, draw) {
    const sheet = document.createElement("canvas");
    sheet.width = sheet.height = size;
    draw(sheet.getContext("2d"), size);
    return sheet;
  }
`;

// js/ridge.js:557-582 `flower(red)`.
const flower = (red) => `
  return paint(256, (ctx) => {
    const red = ${red};
    for (let j = 0; j < 3; j++) {
      const x = 64 + j * 64,
        y = roll(30, 139),
        bend = roll(-43, 40);
      ctx.strokeStyle = "#627132";
      ctx.lineWidth = 4;
      ctx.beginPath();
      ctx.moveTo(x + bend, 256);
      ctx.quadraticCurveTo(x, 184, x, y);
      ctx.stroke();
      for (let k = 0; k < 6; k++) {
        const a = (k * PI) / 3;
        ctx.fillStyle = red ? ["#fc5527", "#c72e14", "#ff7234"][k % 3] : k % 2 ? "#fff7db" : "#e3dcbc";
        ctx.beginPath();
        ctx.ellipse(x + 11 * cos(a), y + 9 * sin(a), 13, 10, a, 0, 2 * PI);
        ctx.fill();
      }
      ctx.fillStyle = red ? "#612b20" : "#e8a136";
      ctx.beginPath();
      ctx.arc(x, y, 6, 0, PI * 2);
      ctx.fill();
    }
  });`;

export const painters = {
  // js/ridge.js:22-34, the brush grain patched into the stone/bark Lambert (tiled).
  ridge_grain: `{${prelude(417)}
  return paint(512, (ctx, n) => {
    ctx.fillStyle = "#bebbb1";
    ctx.fillRect(0, 0, n, n);
    for (let i = 0; i < 12000; i++) {
      const x = roll(0, n),
        y = roll(0, n),
        w = roll(2, i < 1800 ? 51 : 15);
      ctx.fillStyle = i % 2 ? "#fff5d84d" : "#554f542e";
      ctx.beginPath();
      ctx.ellipse(x, y, w, w * roll(0.08, 0.45), roll(-0.68, 0.08), 0, 2 * PI);
      ctx.fill();
    }
  });
  }`,
  // js/ridge.js:151-172, the seed silk's parachute (not premultiplied: a plain transparent map).
  ridge_fluff: `{${prelude(3458505681)}
  return paint(128, (ctx) => {
    for (let i = 0; i < 72; i++) {
      const a = i * 2.4,
        r = roll(35, 62);
      ctx.strokeStyle = i % 3 ? "#fffbe9cc" : "#ffefc988";
      ctx.lineWidth = roll(0.75, 1.63);
      ctx.beginPath();
      ctx.moveTo(64, 64);
      ctx.quadraticCurveTo(
        64 + cos(a - 0.14) * 21,
        64 + sin(a - 0.14) * 21,
        64 + cos(a) * r,
        64 + sin(a) * r,
      );
      ctx.stroke();
    }
    const wash = ctx.createRadialGradient(64, 64, 1, 64, 64, 57);
    wash.addColorStop(0, "#fffbde4e");
    wash.addColorStop(1, "#ffeebe00");
    ctx.fillStyle = wash;
    ctx.fillRect(0, 0, 128, 128);
  });
  }`,
  // js/ridge.js:396-408, oak leaf sprays. Premultiplied (windMaterial).
  ridge_leaves: `{${prelude(2483321363)}
  return paint(256, (ctx) => {
    for (let j = 0; j < 420; j++) {
      const a = j * 2.4,
        r = 109 * Math.sqrt(roll()),
        x = 128 + r * cos(a),
        y = 128 + 0.86 * r * sin(a);
      const b = Math.round(roll(120, 242) + 0.2 * (128 - y));
      ctx.fillStyle = "rgb(" + b + "," + b + "," + Math.round(b * 0.86) + ")";
      ctx.beginPath();
      ctx.ellipse(x, y, roll(7, 17), roll(3, 7), roll(-1.4, 0.62), 0, 2 * PI);
      ctx.fill();
    }
  });
  }`,
  // js/ridge.js:498-523, ridge grass cards. Premultiplied (windMaterial).
  ridge_grass: `{${prelude(2713568851)}
  return paint(256, (ctx) => {
    for (let j = 0; j < 58; j++) {
      const x = roll(-12, 219),
        h = roll(78, 242),
        lean = roll(12, 62),
        w = roll(4, 11);
      const paint = ctx.createLinearGradient(0, 256, 0, 256 - h);
      paint.addColorStop(0, "#474f43");
      paint.addColorStop(0.67, j % 2 ? "#d6d496" : "#a1ae7c");
      paint.addColorStop(1, "#fff4b6");
      ctx.fillStyle = paint;
      ctx.beginPath();
      ctx.moveTo(x - w, 256);
      ctx.quadraticCurveTo(x, 256 - h * 0.72, x + lean, 256 - h);
      ctx.quadraticCurveTo(x + w, 256 - h * 0.65, x + w, 256);
      ctx.fill();
      if (j % 10 === 0) {
        ctx.fillStyle = "#fff4ca";
        for (let k = 0; k < 6; k++) {
          ctx.beginPath();
          ctx.ellipse(x + lean - k * 1.43 + (k % 2) * 3, 256 - h + k * 4, 2.1, 5, 0.45, 0, PI * 2);
          ctx.fill();
        }
      }
    }
  });
  }`,
  // js/ridge.js:583 `flower(true)`: poppies. Premultiplied.
  ridge_poppy: `{${prelude(1892593400)}${flower(true)}
  }`,
  // js/ridge.js:584 `flower(false)`: wild daisies. Premultiplied.
  ridge_daisy: `{${prelude(1903669556)}${flower(false)}
  }`,
};

export const premultiply = ['ridge_leaves', 'ridge_grass', 'ridge_poppy', 'ridge_daisy'];
