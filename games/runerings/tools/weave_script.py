#!/usr/bin/env python3
"""Turn a Rune Rings play script into a FORGE_SCRIPT that drives the desktop simulator with real
mouse gestures (hold LMB, drag into a verb rune, then into a form rune, ... release).

Usage:  python3 tools/weave_script.py scenario.txt  >  prints the FORGE_SCRIPT string

Scenario lines (one action each, '#' comments):
    look <yaw> <pitch>          set the view (radians)
    wait <frames>
    key <KeyW> <frames>         hold a key
    cast Create.Stone Shape.Plane Bind.Self      weave and release
    cast Divide.Duplicate:4 ...  hold still on Duplicate until the count reaches 4
    cast Force.Lift^+0.3 ...    squeeze grip (RMB) after the form and drag the cursor up 0.3 m first
                                (Force.Spin^0.2,0 drags right instead)
    begin / pairs A.B C.D / verb Shape / form Shape.Plane / end   the same cast in pieces (for mid-cast shots)
    shot <path>
    raw <forge command>         any FORGE_SCRIPT command, e.g. raw move=0,0,0  or  raw key=Tab:1
    exit
"""
import math
import sys

VERBS = ["Reveal", "Create", "Shape", "Break", "Transform", "Divide", "Force", "Bind", "Animate", "Influence"]
ANGLES = [0, 36, 144, 180, 216, 324, 72, 108, 252, 288]
FORM_SLOTS = [0, 1, 5, 2, 4]
FORMS = {
    "Create": ["Stone", "Light", "Water", "Fire", "Plant"],
    "Shape": ["Plane", "Sphere", "Wall", "Ring", "Line"],
    "Transform": ["Grow", "Shrink", "Harden", "Soften", "Freeze"],
    "Divide": ["Duplicate", "Split", "Scatter"],
    "Force": ["Lift", "Push", "Pull", "Spin", "Compress"],
    "Bind": ["Self", "Target", "Ground", "Together"],
    "Animate": ["Orbit", "Follow", "Seek", "Wander", "Repeat"],
    "Influence": ["Attract", "Repel", "Slow", "Accelerate"],
    "Reveal": ["Properties", "Connections", "Hidden", "Memory"],
    "Break": ["Undo", "Dispel", "Sever", "Shatter"],
}
PX_PER_M = 1 / 0.00055  # must match CURSOR_PER_PX in src/cast.rs
DRAG_M = 0.13  # past the 0.098 m pick distance
STEPS = 3
FPS = 120  # the simulator runs vsynced; frame counts assume a 120 Hz display
LOCK_FRAMES = 32  # > LOCK (0.17 s) even at 120+ fps


def verb_dir(i):
    a = math.radians(ANGLES[i])
    x, y = math.sin(a) * 1.27, math.cos(a) * 0.97
    n = math.hypot(x, y)
    return x / n, y / n


def slot_dir(s):
    a = math.radians(s * 60)
    return math.sin(a), math.cos(a)


def main(path):
    out = []
    f = 10
    for raw in open(path):
        line = raw.split("#")[0].strip()
        if not line:
            continue
        cmd, *args = line.split()
        if cmd == "look":
            out.append(f"{f}:yaw={args[0]}")
            out.append(f"{f}:pitch={args[1]}")
            f += 2
        elif cmd == "wait":
            f += int(args[0])
        elif cmd == "key":
            out.append(f"{f}:key={args[0]}:1")
            f += int(args[1])
            out.append(f"{f}:key={args[0]}:0")
            f += 1
        elif cmd == "shot":
            out.append(f"{f}:shot={args[0]}")
            f += 3
        elif cmd == "raw":
            out.append(f"{f}:{args[0]}")
            f += 2
        elif cmd == "exit":
            out.append(f"{f}:exit")
        elif cmd in ("cast", "begin", "pairs", "verb", "form", "end"):
            # cast = begin + pairs + end; "verb X" drags into a verb rune only (to screenshot the form ring).
            if cmd in ("cast", "begin"):
                out.append(f"{f}:lmb=1")
                f += 2

            def drag(dx, dy):
                nonlocal f
                for _ in range(STEPS):
                    px, py = dx * DRAG_M * PX_PER_M / STEPS, -dy * DRAG_M * PX_PER_M / STEPS
                    out.append(f"{f}:mouse={px:.1f},{py:.1f}")
                    f += 1
                f += LOCK_FRAMES

            if cmd == "verb":
                drag(*verb_dir(VERBS.index(args[0])))
            elif cmd == "form":
                verb, form = args[0].split(".")
                drag(*slot_dir(FORM_SLOTS[FORMS[verb].index(form)]))
            elif cmd in ("cast", "pairs"):
                for pair in args:
                    adjust = None
                    if "^" in pair:
                        pair, adjust = pair.split("^")
                    count = None
                    if ":" in pair:
                        pair, count = pair.split(":")
                    verb, form = pair.split(".")
                    drag(*verb_dir(VERBS.index(verb)))
                    drag(*slot_dir(FORM_SLOTS[FORMS[verb].index(form)]))
                    if count:
                        # Duplicate counts 2, 3, ... every 0.62 s while you hold still.
                        f += int((int(count) - 2) * 0.62 * FPS + 30)
                    if adjust:
                        out.append(f"{f}:rmb=1")
                        f += 3
                        ax, ay = (float(v) for v in (adjust.split(",") if "," in adjust else ("0", adjust)))
                        for _ in range(6):
                            out.append(f"{f}:mouse={ax * PX_PER_M / 6:.1f},{-ay * PX_PER_M / 6:.1f}")
                            f += 1
                        out.append(f"{f}:rmb=0")
                        f += LOCK_FRAMES
            if cmd in ("cast", "end"):
                out.append(f"{f}:lmb=0")
                f += 12
        else:
            sys.exit(f"unknown command {cmd}")
    print(";".join(out))


if __name__ == "__main__":
    main(sys.argv[1])
