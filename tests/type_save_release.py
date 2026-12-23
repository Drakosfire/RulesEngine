"""Run python3 tests/lethal_release.py WORKER RELEASE on the paired export."""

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
    for name, tag, op, minimum, base_dice in [
        ("Shatter", "Construct", "disadvantage", 2, 3),
        ("Blight", "Plant", "fail", 4, 8),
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
        assert ask({"save_quote": grant})["decision"]["options"] == list(levels)
        for level in levels:
            quote = ask({"save_quote": dict(grant, slot=level)})
            assert quote["type_save"] == {"op": op, "type": tag}
            assert quote["payment"] == dict(slot=level, spent=1, remaining=0)
            assert quote["count"] == base_dice + level - minimum and quote["sides"] == 8
            if op == "fail":
                assert (
                    quote["visible"]
                    and quote["alternative"]["effect"] == "withers_and_dies"
                )
            else:
                assert (
                    quote["radius"] == 10
                    and quote["object_damage"]["amount"] == "shared_roll"
                )
        exercise(ask, row, tag, op, minimum, base_dice)
    print(
        "14 slot quotes, matched and unmatched saves, shared damage, forced failure, stale and missing facts passed"
    )


def exercise(ask, row, tag, op, level, dice):
    targets = ["match", "ordinary"] if op == "disadvantage" else ["match"]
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

    facts = {
        k: dict(
            scope="character",
            bonuses={"constitution": 0},
            type_answer=dict(tag=tag, matches=k == "match"),
        )
        for k in targets
    }
    if op == "fail":
        facts["match"]["bonuses"] = {}
    faces = [1] * dice
    if dice % 2 == 0:
        faces[0] = 2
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

    who = facts["match"]
    answer = who.pop("type_answer")
    assert run()["status"] == "invalid"
    who["type_answer"] = dict(answer, tag="Creature")
    assert run()["status"] == "invalid"
    who["type_answer"] = answer
    q = run()
    assert q == run() and not q["missing"], q
    initial = '["initial","match"]'
    if op == "fail":
        assert q["settled"] and q["rolls"][initial]["forced"]
        assert q["proposal"]["event"]["life"]["match"]["hp"] == 100 - sum(faces)
        trial["answers"][initial] = dict(request="x", d20=[20], dice={})
        assert run()["status"] == "invalid"
        trial["answers"] = {}
        who["type_answer"]["matches"] = False
        who["bonuses"] = {"constitution": 0}
        q = run()
    assert q["proposal"] is None
    for key, r in q["rolls"].items():
        disadvantage = op == "disadvantage" and key == initial
        assert r["mode"] == ("disadvantage" if disadvantage else "normal")
        trial["answers"][key] = dict(
            request=r["request"], d20=[20, 1] if disadvantage else [20], dice={}
        )
    outcome = run()
    assert outcome["settled"] and outcome == run()
    for k in targets:
        failed = op == "disadvantage" and k == "match"
        assert outcome["proposal"]["event"]["life"][k]["hp"] == 100 - (
            sum(faces) if failed else sum(faces) // 2
        )
    who["type_answer"]["matches"] = not who["type_answer"]["matches"]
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
