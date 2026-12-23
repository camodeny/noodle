// Canvas painters of the orchard (world/orchard.rs). See ../bake_textures.mjs.
// Each entry: name -> the prototype's canvas code, verbatim, as a function body that returns the canvas.

export const painters = {
  // js/vegetation.js:8-30 `blossomPaint`: leaf shadows and broken highlights on the blossom tufts. Opaque.
  orchard_blossom: `{
      const c = document.createElement("canvas");
      c.width = 512;
      c.height = 256;
      const g = c.getContext("2d"),
        wash = g.createLinearGradient(0, 0, 0, 256);
      wash.addColorStop(0, "#fffcee");
      wash.addColorStop(0.47, "#dfdaab");
      wash.addColorStop(1, "#445467");
      g.fillStyle = wash;
      g.fillRect(0, 0, 512, 256);
      for (let j = 0; j < 850; j++) {
        const x = rand(0, 512),
          y = rand(0, 256),
          r = rand(1, 4);
        g.fillStyle = j % 2 ? "#ffe7d95e" : "#242b4329";
        for (let k = 0; k < 5; k++) {
          g.beginPath();
          g.arc(x + Math.sin(k * 1.257) * r, y + Math.cos(k * 1.257) * r, r * 0.82, 0, 6.29);
          g.fill();
        }
      }
    return c;
  }`,
  // js/vegetation.js:98-115, the blossom florets' scalloped cutout (alphaTest 0.55, not premultiplied: three.js
  // uploaded it straight, so filtering mixes in the black of the transparent texels as it did there).
  orchard_floret: `{
      const c = document.createElement("canvas");
      c.width = c.height = 192;
      const g = c.getContext("2d");
      for (let i = 0; i < 190; i++) {
        const a = i * 2.4,
          r = Math.sqrt(Math.random()) * 77,
          x = 96 + Math.cos(a) * r,
          y = 96 + Math.sin(a) * r * 0.82;
        const b = Math.floor(239 - y * 0.38 + rand(-24, 32));
        g.fillStyle = "rgb(255," + b + "," + b + ")";
        for (let k = 0; k < 5; k++) {
          g.beginPath();
          g.ellipse(x + Math.cos(k * 1.257) * 9, y + Math.sin(k * 1.257) * 9, 8, 3, k * 1.257, 0, 6.29);
          g.fill();
        }
      }
    return c;
  }`,
};
