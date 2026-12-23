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

    row = next(
        r
        for r in json.loads((folder / "saves.json").read_text())["rows"]
        if r["name"] == "Cone of Cold"
    )
    grant = dict(
        actor="source",
        action=row["action"],
        dc=15,
        turn_spends=0,
        caps={str(i): 1 for i in range(5, 10)},
        remaining={str(i): 1 for i in range(5, 10)},
    )
    assert ask({"save_quote": grant})["decision"]["options"] == [5, 6, 7, 8, 9]
    assert ask({"save_quote": dict(grant, turn_spends=1)})["status"] == "hold"
    targets = ["monster", "character", "massive", "resistant"]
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

    term = {"kind": "frozen_statue", "until": "thawed"}
    for level in range(5, 10):
        quote = ask({"save_quote": dict(grant, slot=level)})
        assert quote.get("on_death") == term, quote
        assert (quote["count"], quote["sides"]) == (level + 3, 8)
        assert quote["shape"] == "cone" and quote["extent"] == 60
    actors["monster"]["hp"] = actors["character"]["hp"] = 4
    actors["massive"].update(hp=4, maximum=5)
    actors["resistant"].update(
        hp=6,
        defenses=[
            dict(
                key="cold",
                source="fixture",
                kind="resistance",
                damage_types=["Cold"],
                qualifiers=[],
                bypasses=[],
            )
        ],
    )
    trial = dict(
        snapshot=snap,
        expected=digest(snap),
        caster="source",
        dc=15,
        cast=dict(
            id="trial",
            action=row["action"],
            ruleset=base["ruleset"],
            level={"slot": 5},
            faces=[2] + [1] * 7,
        ),
        targets=targets,
        facts={
            k: dict(
                scope="monster" if k in ("monster", "resistant") else "character",
                bonuses={"constitution": 0},
            )
            for k in targets
        },
        ledger=[],
        histories={},
        repeat_dc={},
        answers={},
    )

    def run():
        trial["answers"] = {}
        pending = ask({"save_damage": trial})
        assert "proposal" in pending and pending["proposal"] is None, pending
        for key, roll in pending["rolls"].items():
            trial["answers"][key] = dict(
                request=roll["request"],
                d20=[20 if json.loads(key)[1] == "monster" else 1],
                dice={},
            )
        return ask({"save_damage": trial})

    result = run()
    assert result.get("settled"), result
    proposal = result["proposal"]
    assert proposal["death_markers"] == {"monster": term, "massive": term}
    life = proposal["event"]["life"]
    assert (
        life["character"]["hp"] == 0
        and life["character"]["incapacitated"]
        and not life["character"]["dead"]
    )
    assert life["resistant"]["hp"] == 2
    for t in targets:
        actors[t].update(hp=100, maximum=100)
    trial["expected"] = digest(snap)
    assert run()["proposal"]["death_markers"] == {}
    actors["monster"]["hp"] = 0
    trial["expected"] = digest(snap)
    assert run().get("proposal") is None
    print(
        "Five levels, lethal save, unconsciousness, massive death, mitigation and prior zero passed"
    )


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
