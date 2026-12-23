"""Run python3 tests/mixed_save_release.py WORKER RELEASE on the paired export."""

import hashlib
import json
import subprocess
import sys
from pathlib import Path


def digest(value):
    return hashlib.sha256(
        json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def run(worker, folder):
    def ask(v):
        print(json.dumps(v), file=worker.stdin, flush=True)
        return json.loads(worker.stdout.readline())

    rows = json.loads((folder / "saves.json").read_text())["rows"]
    for name, minimum, types in [
        ("Flame Strike", 5, ["Fire", "Radiant"]),
        ("Ice Storm", 4, ["Bludgeoning", "Cold"]),
        ("Meteor Swarm", 9, ["Bludgeoning", "Fire"]),
    ]:
        row = next(x for x in rows if x["name"] == name)
        levels = range(minimum, 10)
        pools = {str(i): 1 for i in levels}
        grant = dict(
            actor="source",
            action=row["action"],
            dc=15,
            turn_spends=0,
            caps=pools,
            remaining=pools,
        )
        for level in levels:
            quote = ask({"save_quote": dict(grant, slot=level)})
            assert quote["mixed"] == row["save"]["mixed"]
            assert quote["mixed"]["types"] == types
            assert quote["payment"] == dict(slot=level, spent=1, remaining=0)
            if minimum == 4:
                assert quote["terrain"] == row["save"]["terrain"]
                assert quote["pools"] == row["save"]["pools"]
                assert quote["roll_pools"] == [
                    {"type": types[0], "count": level - 2, "sides": 10},
                    {"type": types[1], "count": 4, "sides": 6},
                ]
                exercise(ask, row, types, level, level - 2, True)
                continue
            assert "roll_pools" not in quote
            dice = level if minimum == 5 else 20
            assert (quote["count"], quote["sides"]) == (dice, 6)
            exercise(ask, row, types, level, dice)
    print(
        "Twelve slot quotes, typed defenses, split saves, single buffer, overlap, incomplete and stale controls passed"
    )


def exercise(ask, row, types, level, dice, variable=False):
    targets = ["save", "fail", "immune", "split"]
    actors = {
        t: dict(
            origin=t,
            features=[],
            features_complete=True,
            defenses=[],
            defenses_complete=True,
            hp=100,
            maximum=100,
            temporary=0,
            waiting=False,
        )
        for t in targets + ["source"]
    }
    base = dict(
        schema="combat_actor_snapshot_v1",
        world="world",
        encounter="test",
        revision=1,
        record="1" * 64,
        review="2" * 64,
        ruleset="srd-5.2.1",
        tick=10,
        actors=actors,
        effects={},
    )
    snap = dict(
        schema="combat_interactions_v1",
        base=base,
        conditions={t: [] for t in actors},
        spans={},
    )

    def defense(i, kind):
        return dict(
            key=types[i],
            source="fixture",
            kind=kind,
            damage_types=[types[i]],
            qualifiers=[],
            bypasses=[],
        )

    actors["split"].update(
        temporary=3, defenses=[defense(0, "resistance"), defense(1, "vulnerability")]
    )
    actors["immune"]["defenses"] = [defense(0, "immunity"), defense(1, "immunity")]
    facts = {k: dict(scope="character", bonuses={"dexterity": 0}) for k in targets}
    a = dice if dice % 2 else dice + 1
    b = a + 2
    faces = [1 + a - dice] + [1] * (dice - 1) + [1 + b - dice] + [1] * (dice - 1)
    if variable:
        faces = [10] + [1] * (dice - 1) + [6, 2, 1, 1]
        a, b = dice + 9, 10
    trial = dict(
        snapshot=snap,
        expected=digest(snap),
        caster="source",
        dc=15,
        cast=dict(
            id="trial",
            action=row["action"],
            ruleset=base["ruleset"],
            level={"slot": level},
            faces=faces,
        ),
        targets=targets,
        facts=facts,
        ledger=[],
        histories={},
        repeat_dc={},
        answers={},
    )

    def run():
        return ask({"save_damage": trial})

    if variable:
        for index, bad in [(0, 11), (dice, 7)]:
            trial["cast"]["faces"] = faces[:index] + [bad] + faces[index + 1 :]
            assert run()["status"] == "invalid"
    trial["cast"]["faces"] = faces[:-1]
    assert run()["status"] == "invalid"
    trial["cast"]["faces"] = faces
    trial["targets"] = targets + ["fail"]
    assert run()["status"] == "invalid"
    trial["targets"] = targets
    q = run()
    assert len(q["rolls"]) == 4 and not q["missing"]
    for key, r in q["rolls"].items():
        trial["answers"][key] = dict(
            request=r["request"],
            d20=[20 if json.loads(key)[1] == "save" else 1],
            dice={},
        )
    result = run()
    assert result["settled"] and result == run()
    life = result["proposal"]["event"]["life"]
    assert life["save"]["hp"] == 100 - a // 2 - b // 2
    assert life["fail"]["hp"] == 100 - a - b
    assert life["immune"]["hp"] == 100
    assert life["split"]["hp"] == 103 - a // 2 - 2 * b
    faces[0] += -1 if variable else 1
    assert run()["status"] == "invalid"


if __name__ == "__main__":
    with subprocess.Popen(
        [sys.argv[1], sys.argv[2], "--stdio"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    ) as worker:
        try:
            run(worker, Path(sys.argv[2]))
        finally:
            worker.stdin.close()
