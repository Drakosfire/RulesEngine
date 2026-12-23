"""python tests/next_roll_release.py WORKER RELEASE"""

import json
import subprocess
import sys

from condition_release import digest


def fixture(ask):
    actors = {
        i: dict(
            origin=i,
            features=[],
            features_complete=True,
            defenses=[],
            defenses_complete=True,
            hp=100,
            maximum=100,
            temporary=0,
            waiting=False,
        )
        for i in ["caster", "target", "other"]
    }
    base = dict(
        schema="combat_actor_snapshot_v1",
        world="w",
        encounter="e",
        revision=1,
        record="1" * 64,
        review="2" * 64,
        ruleset="srd-5.2.1",
        tick=1,
        actors=actors,
        effects={},
    )
    snap = dict(
        schema="combat_interactions_v1",
        base=base,
        conditions={k: [] for k in actors},
        spans={},
    )

    def attack(action, active):
        review = dict(
            actor="caster",
            origin="caster",
            snapshot=digest(snap),
            grant=dict(
                action=action,
                level=5,
                class_level=5,
                modifier=4,
                proficiency=3,
                turn_spends=0,
                remaining={str(n): 1 for n in range(1, 10)},
            ),
            next_attacks=active,
        )
        state = dict(
            schema="combat_attacks_v1",
            interaction=snap,
            review=review,
            ac={k: 15 for k in actors},
        )
        return dict(
            snapshot=state,
            expected=digest(state),
            cast="trial",
            ledger=[],
            ordered=True,
            eligible={
                i: dict(advantage=False, disadvantage=False, scope="character")
                for i in actors
            },
            answers=[],
        )

    def reply(data, value):
        q = ask(data)
        assert "request" in q and "events" not in q, q
        data["answers"].append(dict(request=q["request"], value=value))
        return q["decision"]

    return snap, attack, reply


def run(ask):
    snap, attack, reply = fixture(ask)
    base = snap["base"]

    def grant(effect, key):
        assert effect["program"] == digest(effect["change"])
        return dict(id=key, **{k: effect[k] for k in ["action", "target", "program"]})

    for slot in range(1, 10):
        for face in [1, 15, 20]:
            data = attack("spell_guiding_bolt", [])
            assert reply(data, slot)["options"] == list(range(1, 10))
            reply(data, ["target"])
            reply(data, dict(d20=[face], dice={}))
            if face != 1:
                count = (3 + slot) * (2 if face == 20 else 1)
                assert (
                    reply(data, dict(faces=[1] * count, apply=False))["count"] == count
                )
            result = ask(data)
            assert result["payment"] == dict(slot=slot, spent=1, remaining=0)
            (event,) = result["events"]
            assert ("timed_effect" in event) == (face != 1)
            if face != 1:
                assert event["life"]["hp"] == 100 - count
                incoming = grant(event["timed_effect"], "in")
    for level, count in [
        (1, 1),
        (4, 1),
        (5, 2),
        (10, 2),
        (11, 3),
        (16, 3),
        (17, 4),
        (20, 4),
    ]:
        action = "spell_vicious_mockery"
        quote = ask(dict(save_quote=dict(action=action, level=level, dc=15)))
        assert (
            quote["count"] == count
            and quote["payment"] is None
            and quote["perception"] == "see_or_hear"
        ), quote
        trial = dict(
            snapshot=snap,
            expected=digest(snap),
            caster="other",
            dc=15,
            cast=dict(
                id="mock",
                action=action,
                ruleset=base["ruleset"],
                level={"character": level},
                faces=[1] * count,
            ),
            targets=["caster"],
            facts={"caster": dict(scope="character", bonuses={"wisdom": 0})},
            ledger=[],
            histories={},
            repeat_dc={},
            answers={},
        )
        q = ask(dict(save_damage=trial))
        assert not q.get("settled") and "rolls" in q, q
        ((key, roll),) = q["rolls"].items()
        for face in [14, 15]:
            trial["answers"][key] = dict(request=roll["request"], d20=[face], dice={})
            result = ask(dict(save_damage=trial))
            assert result.get("settled"), result
            proposal = result["proposal"]
            assert proposal["event"]["life"]["caster"]["hp"] == 100 - (
                count if face == 14 else 0
            )
            assert ("timed_effect" in proposal) == (face == 14)
            if face == 14:
                assert proposal["timed_effect"]["change"] == quote["on_failure"]
                outgoing = grant(proposal["timed_effect"], "out")

    for active, targets, modes, used in [
        ([incoming], ["target", "target"], ["advantage", "normal"], [["in"], []]),
        ([incoming], ["other", "target"], ["normal", "advantage"], [[], ["in"]]),
        ([outgoing], ["other", "target"], ["disadvantage", "normal"], [["out"], []]),
        (
            [incoming, outgoing],
            ["target", "target"],
            ["normal", "normal"],
            [["in", "out"], []],
        ),
        (
            [incoming, dict(incoming, id="second")],
            ["target", "target"],
            ["advantage", "normal"],
            [["in", "second"], []],
        ),
        (
            [dict(outgoing, target="target")],
            ["target", "other"],
            ["normal", "normal"],
            [[], []],
        ),
    ]:
        data = attack("spell_eldritch_blast", active)
        reply(data, targets)
        for mode in modes:
            decision = reply(
                data, dict(d20=[1] if mode == "normal" else [1, 1], dice={})
            )
            assert decision["mode"] == mode, decision
        result = ask(data)
        assert result == ask(data)
        assert [e.get("consumed", []) for e in result["events"]] == used
        assert not any(e["hit"] for e in result["events"])
        data["snapshot"]["review"]["next_attacks"] = []
        data["expected"] = digest(data["snapshot"])
        assert ask(data)["status"] == "invalid"

    for active in [
        [incoming, incoming],
        [dict(outgoing, program=incoming["program"])],
        [dict(incoming, action="other")],
        [dict(incoming, target="unknown")],
        [dict(outgoing, mode="advantage")],
    ]:
        assert ask(attack("spell_fire_bolt", active))["status"] == "invalid"
    print(
        "27 paid attacks, 16 saves, six two-beam replays and stale or forged terms checked"
    )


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
