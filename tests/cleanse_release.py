"""Replay both removal modes against the paired release."""

import json
import subprocess
import sys
from pathlib import Path


def run(worker, folder):
    def ask(**data):
        print(json.dumps({"save_quote": data}), file=worker.stdin, flush=True)
        return json.loads(worker.stdout.readline())

    rows = json.loads((folder / "saves.json").read_bytes())["recovery"]
    cases = {r["name"]: r for r in rows if "removal" in r}
    assert set(cases) == {"Heal", "Lesser Restoration"}
    for name, row in cases.items():
        heal = name == "Heal"
        levels = list(range(6 if heal else 2, 10))
        pools = {str(i): 1 for i in levels}
        facts = dict(
            hp=10,
            maximum=200,
            temporary=12,
            conditions=["Prone", "Paralyzed", "poisoned", "Blinded"],
        )
        candidates = dict(
            x=facts,
            full=dict(facts, hp=200),
            healthy=dict(facts, hp=200, conditions=[]),
            duplicate=dict(facts, conditions=["Blinded", "blinded"]),
            hurt=dict(facts, conditions=[]),
        )
        base = dict(
            action=row["action"],
            actor="caster",
            cast="c",
            revision=1,
            turn_spends=0,
            caps=pools,
            remaining=pools,
            candidates=candidates,
        )
        assert ask(**base)["decision"]["options"] == levels
        for level in levels:
            data = dict(base, slot=level)
            q = ask(**data)
            assert q["removal"] == row["removal"] and q["program"] == row["program"]
            assert set(q["options"]) == (
                {"x", "full", "hurt"} if heal else {"x", "full"}
            )
            choices = (
                ["Blinded", "Poisoned"]
                if heal
                else ["Blinded", "Paralyzed", "Poisoned"]
            )
            assert q["options"]["x"]["choices"] == choices
            assert q["options"]["full"]["restored"] == 0
            v = dict(data, confirmed=True, target="x")
            if not heal:
                v["choice"] = "Poisoned"
            result = ask(**v)
            assert result["payment"] == dict(slot=level, remaining=0, spent=1)
            assert result["removed"] == (choices if heal else ["Poisoned"])
            assert result["hp"] == (80 + (level - 6) * 10 if heal else 10)
            assert result["temporary"] == 12
            blocked = dict(
                x=dict(facts, regain_hp_blocked=True),
                hurt=dict(facts, regain_hp_blocked=True, conditions=[]),
            )
            blocked_quote = ask(**dict(data, candidates=blocked))
            assert blocked_quote["options"] == {
                "x": {"choices": choices, "restored": 0}
            }
            cured = ask(**dict(v, candidates=blocked))
            assert cured["removed"] == result["removed"]
            assert cured["hp"] == 10 and cured["temporary"] == 12
            assert cured["payment"] == result["payment"]
            assert (
                ask(**dict(v, candidates=blocked, target="hurt"))["status"] == "invalid"
            )
            for change in [
                dict(target="duplicate"),
                dict(choice="Prone"),
                dict(confirmed=False),
                dict(faces=[1]),
                dict(candidates=dict(x=dict(facts, hp=0))),
            ]:
                assert ask(**dict(v, **change))["status"] == "invalid"
            if heal:
                assert (
                    ask(**dict(v, candidates=dict(x=dict(facts, hp=195))))["restored"]
                    == 5
                )
            else:
                assert (
                    ask(**dict(data, confirmed=True, target="x"))["status"] == "invalid"
                )
    print(
        "12 funded levels, choice and all, cap, full HP, duplicate source and stale choice controls passed"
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
