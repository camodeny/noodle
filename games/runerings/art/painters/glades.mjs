// Canvas painters of the four outer gardens (world/glades.rs). See ../bake_textures.mjs.
// Each entry: name -> the prototype's canvas code, verbatim, as a function body that returns the canvas.

export const painters = {
  // js/glades.js:247-262, the name plaque over each causeway's outer gate. The prototype painted one 512 x 120
  // canvas per glade; here the four are stacked into one atlas (rows in glade order, js/terrain.js `glades`) so all
  // plaques draw in one call. The code inside the loop is the prototype's, with `site.name` from the loop and the
  // drawing shifted down by one row per glade.
  glades_plaques: `{
      const c = document.createElement("canvas");
      c.width = 512;
      c.height = 480;
      const names = ["Starfall Court", "Bellwood", "Buttoncap Village", "Lotus Spring"];
      for (const [i, name] of names.entries()) {
        const site = { name };
        const g = c.getContext("2d");
        g.save();
        g.translate(0, i * 120);
        g.fillStyle = "#3d2549";
        g.strokeStyle = "#ffd48b";
        g.lineWidth = 6;
        g.beginPath();
        g.roundRect(4, 4, 504, 112, 32);
        g.fill();
        g.stroke();
        g.fillStyle = "#fff3ca";
        g.font = "italic bold 55px Georgia,serif";
        g.textAlign = "center";
        g.textBaseline = "middle";
        g.fillText(site.name, 256, 63, 460);
        g.restore();
      }
      return c;
    }`,
};
