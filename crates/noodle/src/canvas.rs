//! Words and simple shapes, drawn by the browser's own 2D canvas into a texture. Draw once, or when something changes:
//! it is quick, but not for every frame.
//!
//! ```ignore
//! let mut c = Canvas::new(1024, 232);
//! c.fill("rgba(23, 41, 33, 0.88)").round_rect(8.0, 8.0, 1008.0, 216.0, 40.0);
//! c.font("600 62px system-ui").fill("#fff").text("Well done", 512.0, 100.0, Align::Center);
//! let texture = engine.render.add_canvas(&c);
//! let look = engine.render.add_look(Look::sheet(texture));
//! ```
//!
//! Colours and fonts are written as in CSS. Anything else the canvas can do is reachable with [`Canvas::call`] and
//! [`Canvas::set`], by the browser's names for it. Positions are in pixels from the top left.

use crate::host;
use crate::math::*;
use crate::mesh::Mesh;
use crate::render::*;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub(crate) ops: String,
    font: String,
}

/// A screen colour as CSS.
pub fn css(c: Vec3, alpha: f32) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
    format!("rgba({}, {}, {}, {alpha})", b(c.x), b(c.y), b(c.z))
}

/// How wide a line of text would be, in pixels.
pub fn text_width(font: &str, text: &str) -> f32 {
    host::measure_text(font.as_ptr(), font.len(), text.as_ptr(), text.len())
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Canvas {
        let mut c = Canvas { width, height, ops: String::new(), font: String::new() };
        c.set("textBaseline", "middle");
        c.font("16px system-ui");
        c
    }
    fn string(&mut self, s: &str) {
        self.ops += "\t'";
        self.ops.extend(s.chars().map(|c| if c.is_control() { ' ' } else { c }));
    }
    fn numbers(&mut self, args: &[f32]) {
        args.iter().for_each(|a| write!(self.ops, "\t{a}").unwrap());
    }
    /// Any canvas method that takes numbers: `c.call("moveTo", &[10.0, 20.0])`.
    pub fn call(&mut self, method: &str, args: &[f32]) -> &mut Canvas {
        self.ops += method;
        self.numbers(args);
        self.ops += "\n";
        self
    }
    /// Any canvas property: `c.set("lineCap", "round")`.
    pub fn set(&mut self, property: &str, value: &str) -> &mut Canvas {
        self.ops += property;
        self.ops += "=";
        self.string(value);
        self.ops += "\n";
        self
    }
    pub fn fill(&mut self, color: &str) -> &mut Canvas {
        self.set("fillStyle", color)
    }
    pub fn line(&mut self, color: &str, width: f32) -> &mut Canvas {
        self.set("strokeStyle", color);
        self.set("lineWidth", &width.to_string())
    }
    /// Fill with a gradient between two points. Stops go from 0 to 1.
    pub fn fill_linear(&mut self, from: [f32; 2], to: [f32; 2], stops: &[(f32, &str)]) -> &mut Canvas {
        self.gradient("linear", &[from[0], from[1], to[0], to[1]], stops)
    }
    /// Fill with a gradient from a point out to a radius.
    pub fn fill_radial(&mut self, at: [f32; 2], radius: f32, stops: &[(f32, &str)]) -> &mut Canvas {
        self.gradient("radial", &[at[0], at[1], 0.0, at[0], at[1], radius], stops)
    }
    fn gradient(&mut self, kind: &str, shape: &[f32], stops: &[(f32, &str)]) -> &mut Canvas {
        self.ops += "fillStyle:";
        self.ops += kind;
        self.ops += "=";
        self.numbers(shape);
        for (at, color) in stops {
            self.numbers(&[*at]);
            self.string(color);
        }
        self.ops += "\n";
        self
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) -> &mut Canvas {
        self.call("fillRect", &[x, y, w, h])
    }
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, corner: f32) -> &mut Canvas {
        self.call("beginPath", &[]).call("roundRect", &[x, y, w, h, corner]).call("fill", &[])
    }
    pub fn round_rect_line(&mut self, x: f32, y: f32, w: f32, h: f32, corner: f32) -> &mut Canvas {
        self.call("beginPath", &[]).call("roundRect", &[x, y, w, h, corner]).call("stroke", &[])
    }
    pub fn circle(&mut self, x: f32, y: f32, radius: f32) -> &mut Canvas {
        self.call("beginPath", &[]).call("arc", &[x, y, radius, 0.0, std::f32::consts::TAU]).call("fill", &[])
    }
    /// A closed shape. For just its outline, `call("stroke", &[])` after it.
    pub fn polygon(&mut self, points: &[[f32; 2]]) -> &mut Canvas {
        self.call("beginPath", &[]);
        points.iter().for_each(|p| {
            self.call("lineTo", p);
        });
        self.call("closePath", &[]).call("fill", &[])
    }
    /// `"600 40px Georgia"`: weight, size, name.
    pub fn font(&mut self, font: &str) -> &mut Canvas {
        self.font = font.to_string();
        self.set("font", font)
    }
    /// One line of text. `y` is its middle.
    pub fn text(&mut self, text: &str, x: f32, y: f32, align: Align) -> &mut Canvas {
        self.set("textAlign", ["left", "center", "right"][align as usize]);
        self.ops += "fillText";
        self.string(text);
        self.numbers(&[x, y]);
        self.ops += "\n";
        self
    }
    /// Text broken into lines no wider than `width`, the first in the middle of a row that starts at `y`. Returns
    /// where the row after the last one starts.
    pub fn paragraph(&mut self, text: &str, x: f32, y: f32, width: f32, line_height: f32, align: Align) -> f32 {
        let font = self.font.clone();
        let mut y = y;
        for part in text.split('\n') {
            let mut line = String::new();
            for word in part.split_whitespace() {
                let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if !line.is_empty() && text_width(&font, &longer) > width {
                    self.text(&line, x, y + line_height * 0.5, align);
                    y += line_height;
                    line = word.to_string();
                } else {
                    line = longer;
                }
            }
            self.text(&line, x, y + line_height * 0.5, align);
            y += line_height;
        }
        y
    }
}

/// Short words on one texture, a cell for each, so any number of them on show is one draw.
pub struct Labels {
    pub texture: TextureId,
    cells: Vec<(String, [f32; 4])>,
    /// Width of a cell when its height is 1.
    pub aspect: f32,
}
impl Labels {
    /// `draw` paints each word into its cell, which is `width` by `height` pixels with its corner at (0, 0).
    pub fn new(render: &mut Renderer, words: &[&str], width: u32, height: u32, mut draw: impl FnMut(&mut Canvas, &str)) -> Labels {
        let columns = ((words.len() as f32 * height as f32 / width as f32).sqrt().ceil() as u32).max(1);
        let rows = (words.len() as u32).div_ceil(columns).max(1);
        let mut c = Canvas::new(columns * width, rows * height);
        let mut cells = Vec::new();
        for (i, word) in words.iter().enumerate() {
            let (col, row) = (i as u32 % columns, i as u32 / columns);
            c.call("save", &[]).call("translate", &[(col * width) as f32, (row * height) as f32]);
            c.call("beginPath", &[]).call("rect", &[0.0, 0.0, width as f32, height as f32]).call("clip", &[]);
            draw(&mut c, word);
            c.call("restore", &[]);
            let (w, h) = (1.0 / columns as f32, 1.0 / rows as f32);
            cells.push((word.to_string(), [col as f32 * w, row as f32 * h, w, h]));
        }
        Labels { texture: render.add_canvas(&c), cells, aspect: width as f32 / height as f32 }
    }
    /// Where a word is, for [`Painted::uv`](crate::look::Painted::uv) on a `Mesh::plane(labels.aspect, 1.0)`.
    pub fn uv(&self, word: &str) -> Option<[f32; 4]> {
        self.cells.iter().find(|c| c.0 == word).map(|c| c.1)
    }
}

/// The plain letters `Renderer::text` writes with, drawn once into one texture.
pub(crate) struct Letters {
    look: LookId,
    card: MeshId,
    /// Width of each, as a share of the font size.
    widths: Vec<f32>,
}
const FIRST: u32 = 32;
const COUNT: u32 = 95;
const COLUMNS: u32 = 16;
const FONT: &str = "600 60px system-ui";
const EM: f32 = 60.0;
/// A cell of the sheet, in pixels, and how far into it a letter starts.
const CELL: [f32; 2] = [80.0, 80.0];
const MARGIN: f32 = 10.0;

impl Letters {
    fn new(render: &mut Renderer) -> Letters {
        let rows = COUNT.div_ceil(COLUMNS);
        let mut c = Canvas::new(COLUMNS * CELL[0] as u32, rows * CELL[1] as u32);
        c.font(FONT).fill("#fff").set("textBaseline", "alphabetic");
        let mut widths = Vec::new();
        for i in 0..COUNT {
            let letter = char::from_u32(FIRST + i).unwrap().to_string();
            let (x, y) = ((i % COLUMNS) as f32 * CELL[0], (i / COLUMNS) as f32 * CELL[1]);
            c.text(&letter, x + MARGIN, y + CELL[1] - 20.0, Align::Left);
            widths.push(text_width(FONT, &letter) / EM);
        }
        let texture = render.add_canvas(&c);
        Letters { look: render.add_look(Look::sheet(texture)), card: render.add_painted(&Mesh::plane(1.0, 1.0)), widths }
    }
}

impl Renderer {
    /// Write a line of plain text for this frame, centred on `at` and facing its +Z. `height` is that of a capital
    /// letter, in metres. For numbers that change all the time: every line on show is part of one draw. For other
    /// scripts, fonts and layouts, draw on a [`Canvas`].
    pub fn text(&mut self, at: &Transform, text: &str, height: f32, color: Vec3) {
        let letters = self.letters.take().unwrap_or_else(|| Letters::new(self));
        // Capitals are about 0.72 of the font size.
        let em = height / 0.72;
        let index = |c: char| (c as u32).checked_sub(FIRST).filter(|i| *i < COUNT).unwrap_or('?' as u32 - FIRST);
        let mut x = -0.5 * em * text.chars().map(|c| letters.widths[index(c) as usize]).sum::<f32>();
        let px = em / EM;
        for i in text.chars().map(index) {
            if i > 0 {
                let place = at.point(vec3(x + (CELL[0] * 0.5 - MARGIN) * px, (CELL[1] * 0.5 - 20.0) * px - height * 0.5, 0.0));
                let t = Transform { pos: place, rot: at.rot, scale: vec3(CELL[0] * px, CELL[1] * px, 1.0) };
                let (w, h) = (1.0 / COLUMNS as f32, 1.0 / COUNT.div_ceil(COLUMNS) as f32);
                let cell = [(i % COLUMNS) as f32 * w, (i / COLUMNS) as f32 * h, w, h];
                self.paint(Painted::new(letters.card, letters.look).uv(cell).tint(color), &t);
            }
            x += letters.widths[i as usize] * em;
        }
        self.letters = Some(letters);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn writes_what_the_page_reads() {
        let mut c = Canvas::new(8, 8);
        c.ops.clear();
        c.fill("#fff").circle(1.0, 2.5, 3.0);
        c.text("a\tb", 4.0, 5.0, Align::Center);
        assert_eq!(c.ops, "fillStyle=\t'#fff\nbeginPath\narc\t1\t2.5\t3\t0\t6.2831855\nfill\ntextAlign=\t'center\nfillText\t'a b\t4\t5\n");
        // Ten pixels a letter in tests: three words of four letters fit two to a line of 95.
        c.ops.clear();
        assert_eq!(c.paragraph("aaaa bbbb cccc", 0.0, 0.0, 95.0, 20.0, Align::Left), 40.0);
        assert!(c.ops.contains("'aaaa bbbb\t0\t10") && c.ops.contains("'cccc\t0\t30"));
    }
}
