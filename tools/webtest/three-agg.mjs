import fs from 'fs';
const l = JSON.parse(fs.readFileSync(process.argv[2]));
const by = {};
for (const o of l) {
  const s = (o.site||'?').replace('(parent) ','');
  const key = process.argv[3]==='file' ? s.split(':')[0] : s.split(' < ').slice(0,2).join(' < ');
  const b = by[key] ??= {n:0, vis:0, inst:0, tris:0, cast:0, types:new Set(), mats:new Set()};
  b.n++; if (o.vis) { b.vis++; b.inst+=o.inst; b.tris+=o.tris; if (o.cast) b.cast++; }
  b.types.add(o.type); b.mats.add(o.mat + (o.custom?'*':'') + (o.map?'+map':'') + (o.vc?'+vc':'') + (o.alphaTest?'+aT':'') + (o.transp?'+tr':''));
}
for (const [k,b] of Object.entries(by).sort((a,b)=>b[1].tris-a[1].tris)) console.log(k.padEnd(50), `objs ${b.n} vis ${b.vis} inst ${b.inst} tris ${b.tris} cast ${b.cast}`, [...b.types].join('/'), [...b.mats].join(' '));
