"""Run with worker path and exported Buddy bundle, including RI #210."""

import json
import subprocess
import sys

worker = subprocess.Popen(
    [*sys.argv[1:], "--stdio"], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
)


def ask(**values):
    print(
        json.dumps({"roll_cast": dict(base, **values)}), file=worker.stdin, flush=True
    )
    return json.loads(worker.stdout.readline())


base = dict(
    action="spell_bless",
    actor="a",
    slot=1,
    caps={"1": 3, "2": 2, "9": 1},
    remaining={"1": 2, "2": 1, "9": 1},
    turn_spends=0,
    eligible=list("abcdefghijk"),
    targets=[],
    facts={},
    answers=[],
    confirmed=False,
    dc=14,
)
first = ask()
assert first["decision"]["count"] == 3, first
assert ask(slot=2)["decision"]["count"] == 4
assert ask(slot=9)["decision"]["count"] == 11
assert ask(turn_spends=1)["status"] == "hold"
assert ask(targets=["a", "a"], confirmed=True)["status"] == "invalid"
assert ask(targets=list("abcd"), confirmed=True)["status"] == "invalid"
assert ask(targets=list("abc"), confirmed=True)["recipients"] == list("abc")


def instance(key, spell, start):
    return dict(id=key, spell=spell, potency=4, start=start)


def facts(*effects):
    return dict(modifier=1, advantage=False, disadvantage=False, effects=effects)


old = instance("old", "spell_bless", 1)
new = instance("new", "spell_bless", 2)
other = instance("other", "spell_bane", 3)
base.update(
    action="spell_bane",
    targets=["a", "b"],
    confirmed=True,
    facts={"a": facts(old, new, other), "b": facts()},
)
a = ask()
assert a["decision"]["dice"] == {"new": 4, "other": -4}


def answer(q, n, **dice):
    return dict(request=q["request"], value=dict(d20=[n], dice=dice))


base["answers"].append(answer(a, 11, new=4, other=1))
b = ask()
assert b["decision"]["dice"] == {}
assert ask(dc=15)["status"] == "invalid"
base["answers"].append(answer(b, 12))
assert ask()["recipients"] == ["b"]
base["answers"][-1] = answer(b, 13)
assert ask()["recipients"] == [] and ask()["payment"]["remaining"] == 1
base["answers"] = []
base["facts"]["a"] = facts(old)
assert ask()["decision"]["dice"] == {"old": 4}
worker.stdin.close()
assert worker.wait() == 0
