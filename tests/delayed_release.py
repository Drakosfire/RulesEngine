"""python tests/delayed_release.py WORKER RELEASE"""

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
