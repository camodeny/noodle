#!/usr/bin/env node
// Packs pictures into one KTX2 file of ASTC blocks, a layer each, with their smaller versions. Needs Arm's `astcenc`
// (github.com/ARM-software/astc-encoder), in the PATH or as $ASTCENC, and macOS's `sips` or ImageMagick to resize.
//
//   node tools/ktx2.mjs <out.ktx2> <blocks, such as 6x6> [--linear] <picture> [picture ...]
//
// --linear: numbers rather than colours, such as normals. Load it with `load_texture_array`.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const SIZES = ['4x4', '5x4', '5x5', '6x5', '6x6', '8x5', '8x6', '8x8', '10x5', '10x6', '10x8', '10x10', '12x10', '12x12'];
export function pack(out, blocks, pictures, { linear = false, quality = '-medium' } = {}) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ktx2-')), enc = process.env.ASTCENC ?? 'astcenc', kind = SIZES.indexOf(blocks);
  if (kind < 0) throw new Error(`blocks can be ${SIZES.join(', ')}`);
  const png = (f) => { const b = fs.readFileSync(f); if (b.readUInt32BE(0) !== 0x89504e47) throw new Error(`${f}: PNG, please`); return [b.readUInt32BE(16), b.readUInt32BE(20)]; };
  const [width, height] = png(pictures[0]), levels = Math.floor(Math.log2(Math.max(width, height))) + 1, parts = [];
  for (let l = 0; l < levels; l++) {
    const w = Math.max(1, width >> l), h = Math.max(1, height >> l), layers = [];
    pictures.forEach((p, i) => {
      if (String(png(p)) !== String([width, height])) throw new Error(`${p}: every picture has to be ${width}x${height}`);
      const small = path.join(tmp, `${i}.png`), packed = path.join(tmp, 'x.astc');
      if (l) execFileSync('sips', ['-z', h, w, p, '--out', small], { stdio: 'ignore' }); else fs.copyFileSync(p, small);
      execFileSync(enc, [linear ? '-cl' : '-cs', small, packed, blocks, quality, '-silent']);
      layers.push(fs.readFileSync(packed).subarray(16)); // after astcenc's own header
    });
    parts.push(Buffer.concat(layers));
  }
  fs.rmSync(tmp, { recursive: true });
  const [bw, bh] = blocks.split('x').map(Number), head = Buffer.alloc(80 + levels * 24), dfd = Buffer.alloc(44);
  Buffer.from([0xab, 0x4b, 0x54, 0x58, 0x20, 0x32, 0x30, 0xbb, 0x0d, 0x0a, 0x1a, 0x0a]).copy(head);
  [157 + kind * 2 + !linear, 1, width, height, 0, pictures.length, 1, levels, 0, head.length, dfd.length, 0, 0].forEach((x, i) => head.writeUInt32LE(x, 12 + i * 4));
  // The data format descriptor other KTX2 readers want: one 128-bit ASTC sample.
  [44, 0, 2 | 40 << 16, 162 | 1 << 8 | (linear ? 1 : 2) << 16, (bw - 1) | (bh - 1) << 8, 16, 0, 127 << 16, 0, 0, 0xffffffff].forEach((x, i) => dfd.writeUInt32LE(x >>> 0, i * 4));
  // Smallest first, as the format wants it.
  let at = Math.ceil((head.length + dfd.length) / 16) * 16;
  const body = [Buffer.alloc(at - head.length - dfd.length)];
  for (let l = levels - 1; l >= 0; l--) {
    [at, parts[l].length, parts[l].length].forEach((x, i) => head.writeBigUInt64LE(BigInt(x), 80 + l * 24 + i * 8));
    body.push(parts[l]); at += parts[l].length;
  }
  fs.writeFileSync(out, Buffer.concat([head, dfd, ...body]));
  return { width, height, levels, layers: pictures.length, bytes: at };
}
if (import.meta.filename === fs.realpathSync(process.argv[1] ?? '.')) {
  const args = process.argv.slice(2), linear = args.includes('--linear'), [out, blocks, ...pictures] = args.filter((a) => a !== '--linear');
  if (!pictures.length) { console.error('node tools/ktx2.mjs <out.ktx2> <blocks> [--linear] <picture.png> ...'); process.exit(1); }
  console.log(out, JSON.stringify(pack(out, blocks, pictures, { linear })));
}
