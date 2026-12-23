// Canvas painters of the training garden (world/garden.rs). See ../bake_textures.mjs.
// Each entry: name -> the prototype's canvas code, verbatim, as a function body that returns the canvas.

export const painters = {
  // js/vegetation.js:52-90, "Inlaid compass floor".
  compass: `{
      const c = document.createElement("canvas");
      c.width = c.height = 1024;
      const g = c.getContext("2d");
      g.translate(512, 512);
      g.fillStyle = "#254356";
      g.fillRect(-512, -512, 1024, 1024);
      for (let i = 0; i < 36; i++) {
        g.rotate(Math.PI / 18);
        g.fillStyle = i % 2 ? "#415b69" : "#3c5667";
        g.beginPath();
        g.arc(0, 0, 505, 0.004, 0.17);
        g.lineTo(0, 0);
        g.fill();
        g.strokeStyle = "#d9af76";
        g.lineWidth = 3;
        g.beginPath();
        g.moveTo(402, 0);
        g.lineTo(449, 22);
        g.lineTo(485, 0);
        g.lineTo(449, -22);
        g.closePath();
        g.stroke();
        if (i % 3 === 0) {
          g.fillStyle = "#82e4d5";
          g.beginPath();
          g.arc(449, 0, 8, 0, Math.PI * 2);
          g.fill();
          g.beginPath();
          g.ellipse(180, 0, 208, 56, 0, 0, Math.PI * 2);
          g.stroke();
        }
      }
      for (const r of [68, 91, 265, 388, 396, 489, 497]) {
        g.beginPath();
        g.arc(0, 0, r, 0, 2 * Math.PI);
        g.stroke();
      }
    return c;
  }`,
  // js/vegetation.js:140-172, the meadow's grass-clump cutout. Premultiplied (see PREMULTIPLY).
  meadow_clump: `{
      const canvas = document.createElement("canvas");
      canvas.width = 256;
      canvas.height = 192;
      const ctx = canvas.getContext("2d");
      ctx.lineCap = "round";
      for (const [root, tip, height, width] of [
        [72, 14, 103, 9],
        [96, 56, 144, 8],
        [108, 91, 115, 10],
        [128, 154, 177, 9],
        [143, 195, 126, 8],
        [159, 240, 94, 10],
        [110, 35, 74, 11],
        [134, 129, 111, 9],
        [155, 199, 72, 10],
      ]) {
        const paint = ctx.createLinearGradient(0, 192, 0, 192 - height);
        paint.addColorStop(0, "#706d64");
        paint.addColorStop(0.68, "#eae2ac");
        paint.addColorStop(1, "#ffffeb");
        ctx.strokeStyle = paint;
        for (let i = 0; i < 20; i++) {
          const point = (t) => [root + (tip - root) * t * t, 192 - height * t * (1.45 - 0.45 * t)];
          ctx.beginPath();
          ctx.moveTo(...point(i / 20));
          ctx.lineTo(...point((i + 1) / 20));
          ctx.lineWidth = width * (1.32 - 0.86 * Math.pow(i / 20, 3));
          ctx.stroke();
        }
      }
    return canvas;
  }`,
  // js/solids.js:90-136, the lantern house facade on the ledge.
  facade: `{
      const facade = document.createElement("canvas");
      facade.width = facade.height = 512;
      const g = facade.getContext("2d");
      g.fillStyle = "#6a3755";
      g.fillRect(0, 0, 512, 512);
      for (let i = 0; i < 16; i++) {
        g.fillStyle = i % 2 ? "#ae8456" : "#bc9064";
        g.fillRect(i * 32 + 1, 0, 30, 512);
      }
      for (const y of [52, 92, 465]) {
        g.fillStyle = "#573d2a";
        g.fillRect(0, y, 512, 23);
        g.fillStyle = "#ce8462";
        g.fillRect(0, y, 512, 5);
      }
      for (const x of [0, 470]) {
        g.fillStyle = "#563f2e";
        g.fillRect(x, 0, 42, 512);
        g.fillStyle = "#ffc46d";
        g.fillRect(x, 81, 42, 12);
        g.fillRect(x, 438, 42, 12);
      }
      for (const x of [151, 361]) {
        g.shadowColor = "#ff9547";
        g.shadowBlur = 50;
        g.fillStyle = "#ffda84";
        g.beginPath();
        g.roundRect(x - 69, 157, 138, 200, [69, 69, 8, 8]);
        g.fill();
        g.shadowBlur = 0;
        g.lineWidth = 14;
        g.strokeStyle = "#492843";
        g.stroke();
        g.fillStyle = "#773848";
        g.fillRect(x - 5, 155, 10, 201);
        g.fillRect(x - 70, 235, 140, 10);
        g.fillStyle = "#432344";
        g.fillRect(x - 84, 351, 168, 26);
        for (let j = 0; j < 42; j++) {
          g.fillStyle = ["#448a81", "#2b6166", "#ff99a2", "#fec277"][j % 4];
          g.beginPath();
          g.arc(x + rand(-68, 68), rand(326, 352), rand(5, 13), 0, Math.PI * 2);
          g.fill();
        }
      }
    return facade;
  }`,
};

// Uploaded with premultiplyAlpha in three.js (see bake_textures.mjs).
export const premultiply = ['meadow_clump'];
