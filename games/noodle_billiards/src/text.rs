//! Lettering made of little cubes, three wide and five high, since the engine has no fonts.

use noodle::prelude::*;

/// Five rows of three, top left first.
fn glyph(c: char) -> u16 {
    match c {
        '0' | 'O' => 0b111_101_101_101_111,
        '1' => 0b010_110_010_010_111,
        'I' => 0b111_010_010_010_111,
        '2' => 0b111_001_111_100_111,
        '3' => 0b111_001_111_001_111,
        '4' => 0b101_101_111_001_001,
        '5' | 'S' => 0b111_100_111_001_111,
        '6' => 0b111_100_111_101_111,
        '7' => 0b111_001_001_010_010,
        '8' => 0b111_101_111_101_111,
        '9' => 0b111_101_111_001_111,
        'A' => 0b010_101_111_101_101,
        'B' => 0b110_101_110_101_110,
        'C' => 0b111_100_100_100_111,
        'D' => 0b110_101_101_101_110,
        'E' => 0b111_100_110_100_111,
        'G' => 0b111_100_101_101_111,
        'H' => 0b101_101_111_101_101,
        'K' => 0b101_101_110_101_101,
        'L' => 0b100_100_100_100_111,
        'M' => 0b101_111_111_101_101,
        'N' => 0b110_101_101_101_101,
        'P' => 0b111_101_111_100_100,
        'R' => 0b110_101_110_101_101,
        'T' => 0b111_010_010_010_010,
        'U' => 0b101_101_101_101_111,
        'V' => 0b101_101_101_101_010,
        'W' => 0b101_101_111_111_101,
        'X' => 0b101_101_010_101_101,
        'Y' => 0b101_101_010_010_010,
        '%' => 0b101_001_010_100_101,
        '.' => 0b000_000_000_000_010,
        '-' => 0b000_000_111_000_000,
        _ => 0,
    }
}

/// Draw a line of text for this frame, centred on `at` and facing where `at` faces (its +Z).
pub fn draw(render: &mut Renderer, at: &Transform, text: &str, height: f32, look: &Material) {
    let px = height / 5.0;
    let half = (text.chars().count() as f32 * 4.0 - 1.0) * 0.5;
    for (i, c) in text.chars().enumerate() {
        let bits = glyph(c);
        for row in 0..5 {
            // Neighbouring dots become one bar, which is fewer things to draw.
            let mut x = 0;
            while x < 3 {
                let on = |x: usize| x < 3 && bits >> (14 - row * 3 - x) & 1 == 1;
                let start = x;
                while on(x) {
                    x += 1;
                }
                if x > start {
                    let middle = i as f32 * 4.0 + (start + x) as f32 * 0.5 - half;
                    let p = at.point(vec3(middle * px, (2.0 - row as f32) * px, 0.0));
                    render.draw(render.cube, &Transform { pos: p, rot: at.rot, scale: vec3((x - start) as f32 * px, px, px * 0.4) }, look);
                }
                x += 1;
            }
        }
    }
}
