#!/bin/bash
# usage: compare.sh <forge pkg> <outdir> [names...]   poses below; three.js on :8802, Forge on :8801
pkg=$1; out=$2; shift 2
pose() { case $1 in front) echo 0,1.6,0,0,0;; left) echo 0,1.6,0,60,-5;; right) echo 0,1.6,0,-60,-5;; back) echo 0,1.6,0,180,-5;;
  down) echo 0,1.6,0,10,-35;; over) echo 0,7,9,0,-22;; ledge) echo -2,1.6,-3,50,-5;; far) echo 0,1.6,-14,0,0;; esac; }
names=${@:-front left right back down over}
for n in $names; do
  [ -f $out/three-$n.png ] || node three-inv.mjs "http://localhost:8802/" --pose $(pose $n) --shot $out/three-$n.png > /dev/null &
  node forge-shot.mjs "http://localhost:8801/?emulate&stereo&pkg=$pkg" --pose $(pose $n) --shot $out/forge-$pkg-$n.png &
  wait
  python3 -c "
from PIL import Image
a=Image.open('$out/three-$n.png').crop((0,0,1680,1760)); b=Image.open('$out/forge-$pkg-$n.png').crop((0,0,1680,1760))
c=Image.new('RGB',(3360,1760)); c.paste(a,(0,0)); c.paste(b,(1680,0)); c.resize((1680,880)).save('$out/cmp-$pkg-$n.png')"
  echo $out/cmp-$pkg-$n.png
done
