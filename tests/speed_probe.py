"""Run with the controls binary and the original gated comparison bytes."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

binary, artifact = sys.argv[1:]
calls = 0
base = {"speed": 30, "climb": 5}
increase = dict(
    id="a",
    spell="spell_longstrider",
    source="caster",
    targets=["x", "y"],
    ended=[],
    tick=2,
    seconds=3,
    slot=2,
    trigger="touch",
)
repeat = dict(
    increase, source="another", id="b", tick=4, seconds=6, targets=["x"], slot=1
)
hit = dict(
    id="c",
    spell="spell_ray_of_frost",
    source="enemy",
    targets=["x"],
    ended=[],
    tick=6,
    seconds=7,
    trigger="hit",
)


def check(
    casts, expected=None, *, file=artifact, applies=None, suppressed=None, **overrides
):
    global calls
    request = dict(
        target="x", base=base, tick=8, seconds=8, last_start={"enemy": 5}, casts=casts
    )
    request.update(overrides)
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "query"
        path.write_text(json.dumps(request))
        r = subprocess.run([binary, file, path], capture_output=True, text=True)
    if expected is None:
        assert r.returncode and (
            "InvalidRequest" in r.stderr or "InvalidArtifact" in r.stderr
        ), r
    else:
        assert r.returncode == 0, r.stderr
        output = json.loads(r.stdout)
        assert output["effective"] == expected, output
        for field, value in [("applies", applies), ("suppressed", suppressed)]:
            if value is not None:
                assert output["selection"][field] == value, output
    calls += 1


up = {"speed": 40, "climb": 15}
down = {"speed": 20, "climb": 0}
check([increase], up, seconds=3602)
check([increase], base, seconds=3603)
check([increase, repeat], up, applies=["b"], suppressed=["a"])
check([repeat, increase], up, applies=["b"], suppressed=["a"])
check([increase, dict(repeat, ended=["x"])], up, applies=["a"])
check([dict(increase, ended=["x"])], base)
check([dict(increase, ended=["x"])], up, target="y")
check([increase, repeat], up, seconds=3603, applies=["b"], suppressed=[])
check([increase, repeat], base, seconds=3606)
check([hit], down)
check([hit], base, last_start={"enemy": 7})
check([hit, increase], base, applies=["a", "c"])
check([hit, increase], up, last_start={"enemy": 7})
check([hit, increase], up, target="y")
check([increase], {"speed": 40}, base={"speed": 30})
for slot in range(1, 10):
    ids = ["x"] + [str(i) for i in range(1, slot)]
    check([dict(increase, targets=ids, slot=slot)], up)
    check([dict(increase, targets=ids + ["extra"], slot=slot)])
for patch in [
    dict(slot=0),
    dict(slot=10),
    dict(slot=True),
    dict(trigger="hit"),
    dict(spell="unknown"),
    dict(targets=["x", "x"]),
    dict(ended=["z"]),
    dict(seconds=9),
    dict(tick=9),
]:
    check([dict(increase, **patch)])
check([hit], last_start={})
check([hit], last_start={"enemy": 9})
check([hit], last_start={"enemy": 6})
check([increase, dict(repeat, id="a")])
check([increase, dict(repeat, tick=2)])
check([increase, dict(repeat, seconds=1)])
check([increase], base={})
with tempfile.TemporaryDirectory() as d:
    bad = Path(d) / "tampered"
    bad.write_bytes(Path(artifact).read_bytes() + b" ")
    check([increase], file=bad)
print(calls, "speed controls passed")
