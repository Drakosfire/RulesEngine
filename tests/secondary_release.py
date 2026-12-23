"""Run python3 tests/secondary_release.py WORKER RELEASE on the paired export."""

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

    row = next(
        r
        for r in json.loads((folder / "saves.json").read_text())["rows"]
        if r["name"] == "Chain Lightning"
    )
    grant = dict(
        actor="source",
        action=row["action"],
        dc=15,
        turn_spends=0,
        caps={str(i): 1 for i in range(6, 10)},
        remaining={str(i): 1 for i in range(6, 10)},
    )
    assert ask({"save_quote": grant})["decision"]["options"] == [6, 7, 8, 9]
    assert ask({"save_quote": dict(grant, turn_spends=1)})["status"] == "hold"
    targets = list("zabcdefg")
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

    for level in range(6, 10):
        q = ask({"save_quote": dict(grant, slot=level)})
        assert q.get("selection") == row["save"]["selection"], q
        assert q["target_limit"] == level - 2 and (q["count"], q["sides"]) == (10, 8)
        for count in [1, level - 2, level - 1]:
            ids = targets[:count]
            trial = dict(
                snapshot=snap,
                expected=digest(snap),
                caster="source",
                dc=15,
                cast=dict(
                    id="test",
                    action=row["action"],
                    ruleset=base["ruleset"],
                    level=q["level"],
                    faces=[3] * 10,
                ),
                targets=ids,
                facts={
                    t: dict(
                        scope="character",
                        bonuses={"dexterity": 0},
                        observation=dict(
                            visible=t == "z", cover="half" if t == "a" else "none"
                        ),
                    )
                    for t in ids
                },
                ledger=[],
                histories={},
                repeat_dc={},
                answers={},
            )

            def send(**changes):
                return ask({"save_damage": dict(trial, **changes)})

            pending = send()
            if count > level - 2:
                assert pending["status"] == "invalid", pending
                continue
            assert len(pending.get("rolls", {})) == count, pending
            for key, roll in pending["rolls"].items():
                trial["answers"][key] = dict(request=roll["request"], d20=[13], dice={})
            result = send()
            assert result.get("settled"), result
            assert result["proposal"]["event"]["allocation"]["save"]["amounts"] == {
                t: 15 if t == "a" else 30 for t in ids
            }
            if count > 1:
                assert send(targets=ids[::-1]).get("status") == "invalid"
                trial["facts"]["a"]["observation"]["visible"] = True
                trial["answers"] = {}
                prior = send()
                swapped = send(targets=[ids[1], ids[0], *ids[2:]])
                assert (
                    prior["rolls"][key]["request"] != swapped["rolls"][key]["request"]
                )
                trial["facts"]["a"]["observation"]["cover"] = "total"
                assert send()["status"] == "invalid"
    print("Secondary limits, visibility, role-bound requests and split damage passed")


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
