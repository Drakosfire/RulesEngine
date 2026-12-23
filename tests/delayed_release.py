"""python tests/delayed_release.py WORKER RELEASE"""

from copy import deepcopy
import json
import subprocess
import sys

from next_roll_release import digest, fixture


def run(ask):
    snap, attack, reply = fixture(ask)
    for level in range(2, 10):
        for face in [1, 15, 20]:
            data = attack("spell_acid_arrow", [])
            assert reply(data, level)["options"] == list(range(2, 10))
            reply(data, ["target"])
            reply(data, dict(d20=[face], dice={}))
            count = (level + 2) * (2 if face == 20 else 1)
            faces = [1] * count
            faces[0] += int(count % 2 == 0)
            q = reply(data, dict(faces=faces, apply=False))
            assert q["count"] == count and q["sides"] == 4
            result = ask(data)
            assert result["payment"] == dict(slot=level, spent=1, remaining=0)
            (event,) = result["events"]
            expected = sum(faces) // (2 if face == 1 else 1)
            assert event["life"]["hp"] == 100 - expected
            assert event["hit"] == (face != 1)
            if face == 1:
                assert "delayed" not in event
                continue
            due = event["delayed"]
            assert due["count"] == level and due["sides"] == 4
            assert due["critical"] == (face == 20)
            assert due["target"] == "target" and due["slot"] == level
            assert due["when"] == "end_target_next_turn"
            assert ask(data) == result
            settle(ask, snap, due)

    pools = {str(n): 1 for n in range(4, 10)}
    action = "spell_vitriolic_sphere"
    for level in range(4, 10):
        quote = ask(
            dict(
                save_quote=dict(
                    actor="other",
                    action=action,
                    dc=15,
                    turn_spends=0,
                    caps=pools,
                    remaining=pools,
                    slot=level,
                )
            )
        )
        count = 10 + (level - 4) * 2
        assert quote["count"] == count and quote["delayed"]["base"] == 5
        assert quote["payment"] == dict(slot=level, spent=1, remaining=0)
        targets = ["caster", "target"]
        trial = dict(
            snapshot=snap,
            expected=digest(snap),
            caster="other",
            dc=15,
            cast=dict(
                id="area",
                action=action,
                ruleset=snap["base"]["ruleset"],
                level={"slot": level},
                faces=[2] + [1] * (count - 1),
            ),
            targets=targets,
            facts={
                k: dict(scope="character", bonuses={"dexterity": 0}) for k in targets
            },
            ledger=[],
            histories={},
            repeat_dc={},
            answers={},
        )
        q = ask(dict(save_damage=trial))
        assert q.get("proposal") is None and len(q["rolls"]) == 2, q
        for failed in [[], ["target"], targets]:
            for k, v in q["rolls"].items():
                trial["answers"][k] = dict(
                    request=v["request"],
                    d20=[14 if json.loads(k)[1] in failed else 15],
                    dice={},
                )
            result = ask(dict(save_damage=trial))
            assert result["settled"], result
            proposal = result["proposal"]
            due = proposal["delayed"]
            assert sorted(d["target"] for d in due) == failed
            for item in due:
                settle(ask, snap, item)
            assert len({d["id"] for d in due}) == len(failed)
            assert all(
                d["count"] == 5 and d["slot"] == level and not d["critical"]
                for d in due
            )
            for k in targets:
                assert proposal["event"]["life"][k]["hp"] == 100 - (count + 1) // (
                    1 if k in failed else 2
                )
    print("24 attacks and 18 two-recipient saves")


def settle(ask, base, due):
    target = due["target"]
    x = deepcopy(base)
    row = x["base"]["actors"][target]
    row.update(hp=70, temporary=1)
    x["base"]["revision"] += 1
    x["base"]["tick"] += 3
    trial = dict(
        snapshot=x,
        expected=digest(x),
        due=due,
        actor=dict(scope="character"),
        save_bonuses={},
        ledger=[],
        answers=[],
    )

    def run(**change):
        return ask({"settle_damage": dict(trial, **change)})

    def answer(value):
        q = run()
        assert q["status"] == "ask" and "event" not in q, q
        trial["answers"].append(dict(request=q["request"], value=value))
        return q["decision"]

    assert run(ledger=[due["id"]])["status"] == "invalid"
    assert run(due=dict(due, count=1 + due["count"]))["status"] == "invalid"
    assert run(due=dict(due, target="other"))["status"] == "invalid"
    for doubled in [False, True] if due["critical"] else [False]:
        trial["answers"] = []
        if due["critical"]:
            assert answer(doubled)["kind"] == "later_critical_dice"
        n = due["count"] * (1 + int(doubled))
        q = answer([2] * n)
        assert q["kind"] == "delayed_damage" and q["count"] == n and q["sides"] == 4
        result = run()
        assert result["status"] == "proposal" and result["settled"] == due["id"], result
        assert result["event"]["life"]["hp"] == 71 - 2 * n and "payment" not in result
        assert run() == result
        assert (
            run(answers=trial["answers"] + [trial["answers"][-1]])["status"]
            == "invalid"
        )
    # Defense changes invalidate the prior roll. Reroll against current facts.
    row["defenses"] = [
        dict(
            key="acid",
            source="new",
            kind="resistance",
            damage_types=["Acid"],
            qualifiers=[],
            bypasses=[],
        )
    ]
    trial["expected"] = digest(x)
    assert run()["status"] == "invalid"
    trial["answers"] = []
    if due["critical"]:
        answer(False)
    n = due["count"]
    answer([2] * n)
    assert run()["event"]["life"]["hp"] == 71 - n
    x["base"]["effects"]["focus"] = dict(
        source=target, targets=[], concentration=True, rule="reviewed:maintenance-only"
    )
    trial.update(
        expected=digest(x), answers=[], save_bonuses={target: {"constitution": 1}}
    )
    if due["critical"]:
        answer(False)
    answer([2] * n)
    assert answer(dict(d20=[1], dice={}))["kind"] == "concentration"
    assert run()["ended"] == ["focus"]
    trial["answers"][-1]["value"]["d20"] = [20]
    assert run()["ended"] == []
    row.update(hp=1, temporary=0)
    trial.update(expected=digest(x), answers=[])
    if due["critical"]:
        answer(False)
    answer([2] * n)
    r = run()
    assert r["event"]["life"]["hp"] == 0 and r["ended"] == ["focus"]
    row.update(hp=0)
    x["base"]["effects"] = {}
    trial.update(expected=digest(x), answers=[])
    assert run()["status"] == "hold"
    trial["actor"].update(stable=False, dead=False, successes=0, failures=1)
    if due["critical"]:
        answer(True)
    answer([2] * (2 * n if due["critical"] else n))
    r = run()
    assert r["event"]["life"]["failures"] == 2, r


if __name__ == "__main__":
    with subprocess.Popen(
        [sys.argv[1], sys.argv[2], "--stdio"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    ) as worker:

        def ask(data):
            print(json.dumps(data), file=worker.stdin, flush=True)
            return json.loads(worker.stdout.readline())

        try:
            run(ask)
        finally:
            worker.stdin.close()
