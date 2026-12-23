"""Run python3 tests/condition_release.py WORKER RELEASE on the paired export."""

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
        if r["name"] == "Color Spray"
    )
    grant = dict(
        actor="source",
        action=row["action"],
        dc=15,
        turn_spends=0,
        caps={"1": 2, "2": 1},
        remaining={"1": 1, "2": 1},
    )
    assert ask({"save_quote": grant})["decision"]["options"] == [1, 2]
    assert ask({"save_quote": dict(grant, turn_spends=1)})["status"] == "hold"
    targets = ["miss", "pass", "immune"]
    actors = {
        t: dict(
            origin=t,
            features=[],
            features_complete=True,
            defenses=[],
            defenses_complete=True,
            hp=20,
            maximum=20,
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
    for level in [1, 2]:
        cast = dict(
            id="test",
            grant=dict(grant, slot=level),
            immune={t: t == "immune" for t in targets},
        )
        trial = dict(
            snapshot=snap,
            expected=digest(snap),
            caster="source",
            dc=15,
            cast=cast,
            targets=targets,
            facts={
                t: dict(scope="character", bonuses={"constitution": 2}) for t in targets
            },
            ledger=[],
            histories={},
            repeat_dc={},
            answers={},
        )
        pending = ask({"save_condition": trial})
        assert pending.get("settled") is False and pending["proposal"] is None, pending
        for key, roll in pending["rolls"].items():
            target = json.loads(key)[1]
            trial["answers"][key] = dict(
                request=roll["request"], d20=[13 if target == "pass" else 12], dice={}
            )
        result = ask({"save_condition": trial})
        assert result.get("settled"), result
        proposal = result["proposal"]
        assert (
            proposal["targets"] == ["miss"]
            and proposal["condition"] == row["save"]["on_failure"]
        )
        assert proposal["payment"] == dict(slot=level, remaining=0, spent=1)
        assert proposal["artifact"] == row["program"] and "allocation" not in proposal
        for bad in [
            dict(ledger=["test"]),
            dict(targets=targets + ["miss"]),
            dict(expected="bad"),
            dict(cast=dict(cast, immune={})),
            dict(cast=dict(cast, immune=dict(cast["immune"], miss=True))),
        ]:
            assert ask({"save_condition": dict(trial, **bad)})["status"] == "invalid"

    def attack(target, active, paid=False):
        review = dict(
            actor="source",
            origin="source",
            snapshot=digest(snap),
            grant=dict(
                action="spell_fire_bolt",
                level=5,
                class_level=5,
                modifier=4,
                proficiency=3,
            ),
            condition_sources=active,
        )
        state = dict(
            schema="combat_attacks_v1",
            interaction=snap,
            review=review,
            ac={t: 15 for t in actors},
        )
        data = dict(
            snapshot=state,
            expected=digest(state),
            cast="attack",
            ledger=[],
            ordered=True,
            eligible={
                t: dict(advantage=False, disadvantage=False, scope="character")
                for t in targets
            },
            answers=[],
        )
        if paid:
            review["grant"].update(
                action="spell_ray_of_sickness",
                turn_spends=0,
                remaining={"1": 2, "2": 2, "3": 2},
            )
            data["expected"] = digest(state)
            return data
        pending = ask(data)
        if pending.get("status") == "invalid":
            return pending
        data["answers"].append(dict(request=pending["request"], value=[target]))
        return ask(data)["decision"]

    program = [row["program"]]
    for target, active, mode in [
        ("miss", {"miss": program * 2}, "advantage"),
        ("pass", {"miss": program}, "normal"),
        ("pass", {"source": program}, "disadvantage"),
        ("miss", {"source": program, "miss": program}, "normal"),
        ("miss", {}, "normal"),
    ]:
        roll = attack(target, active)
        assert (
            roll["kind"] == "attack"
            and roll["mode"] == mode
            and roll["count"] == (1 if mode == "normal" else 2)
        ), roll
    assert attack("miss", {"miss": ["unreviewed"]})["status"] == "invalid"

    def paid_attack(slot, face, damage_immune, condition_immune):
        actors["pass"]["defenses"] = (
            [
                dict(
                    key="gm",
                    source="gm",
                    kind="immunity",
                    damage_types=["Poison"],
                    qualifiers=[],
                    bypasses=[],
                )
            ]
            if damage_immune
            else []
        )
        data = attack("pass", {}, True)
        data["eligible"]["pass"]["condition_immune"] = condition_immune

        def respond(value):
            pending = ask(data)
            assert "request" in pending, pending
            data["answers"].append(dict(request=pending["request"], value=value))
            return pending["decision"]

        respond(slot)
        assert respond(["pass"])["count"] == 1
        respond(dict(d20=[face], dice={}))
        count = (slot + 1) * (2 if face == 20 else 1)
        if face != 1:
            decision = respond(dict(faces=[1] * count, apply=False))
            assert decision["count"] == count and decision["sides"] == 8
        result = ask(data)
        assert result.get("payment") == dict(slot=slot, remaining=1, spent=1), result
        (event,) = result["events"]
        assert ("timed_effect" in event) == (face != 1 and not condition_immune)
        if face != 1:
            assert event["life"]["hp"] == 20 - (0 if damage_immune else count), event
        if "timed_effect" in event:
            effect = event["timed_effect"]
            assert effect["program"] == digest(effect["change"])
            return effect["program"]

    for slot in [1, 2, 3]:
        for damage in [False, True]:
            for immune in [False, True]:
                for face in [1, 15, 20]:
                    paid_attack(slot, face, damage, immune)
    poison = [paid_attack(1, 15, False, False)]
    assert attack("miss", {"source": poison})["mode"] == "disadvantage"
    assert attack("miss", {"miss": poison})["mode"] == "normal"
    assert attack("miss", {"source": poison, "miss": program})["mode"] == "normal"

    def melee(action, kind, die, operation, bound, level, count, face, immune):
        actors["pass"]["defenses"] = (
            [
                dict(
                    key="gm",
                    source="gm",
                    kind="immunity",
                    damage_types=[kind],
                    qualifiers=[],
                    bypasses=[],
                )
            ]
            if immune
            else []
        )
        data = attack("pass", {}, True)
        state = data["snapshot"]
        state["review"]["grant"] = dict(
            action=action,
            level=level,
            class_level=level,
            proficiency=2 + (level - 1) // 4,
            modifier=4,
        )
        data["expected"] = digest(state)

        def reply(value):
            pending = ask(data)
            assert pending["status"] == "ask", pending
            data["answers"].append(dict(request=pending["request"], value=value))
            return pending["decision"]

        assert reply(["pass"])["count"] == 1
        assert reply(dict(d20=[face], dice={}))["kind"] == "attack"
        dice = count * (2 if face == 20 else 1)
        if face != 1:
            q = reply(dict(faces=[1] * dice, apply=False))
            assert q["count"] == dice and q["sides"] == die
        result = ask(data)
        assert (
            result["status"] == "proposal"
            and not result.get("payment")
            and result == ask(data)
        ), result
        (event,) = result["events"]
        if face == 1:
            assert "timed_effect" not in event
            return
        assert event["life"]["hp"] == 20 - (0 if immune else dice)
        term = dict(kind="prevent", operation=operation, expires=bound)
        assert event["timed_effect"] == dict(
            source="source",
            target="pass",
            action=action,
            change=term,
            program=digest(term),
        )

    for params in [
        ("spell_chill_touch", "Necrotic", 10, "regain_hp", "source_next_end"),
        (
            "spell_shocking_grasp",
            "Lightning",
            8,
            "opportunity_attack",
            "target_next_start",
        ),
    ]:
        for count, level in enumerate([1, 5, 11, 17], 1):
            for face in [1, 15, 20]:
                for immune in [False, True]:
                    melee(*params, level, count, face, immune)
    print("48 melee hit, miss, immunity, and tier controls passed")
    print("36 paid hit controls and later attack interactions passed")
    print("Split saves, immunity, payment, stale replies and later attack modes passed")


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
