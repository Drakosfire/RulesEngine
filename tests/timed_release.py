"""Exercise the real paid factory, including levels above the save target limit."""

import json
import subprocess
import sys
from pathlib import Path


def run(worker, folder):
    rows = json.loads((folder / "saves.json").read_bytes())["timed"]
    row = rows[0]
    assert row["name"] == "Longstrider"
    pools = {str(i): 2 for i in range(1, 10)}
    people = [str(i) for i in range(10)]
    request = dict(
        action=row["action"],
        actor="0",
        cast="token",
        revision=1,
        version="reading",
        occurrence="sheet",
        caps=pools,
        remaining=pools,
        turn_spends=0,
        eligible=people,
        targets=[],
        confirmed=False,
    )

    def ask(**changes):
        print(
            json.dumps({"save_quote": {**request, **changes}}),
            file=worker.stdin,
            flush=True,
        )
        return json.loads(worker.stdout.readline())

    assert ask()["decision"]["options"] == list(range(1, 10))
    assert ask(remaining={"1": 0, "8": 1})["decision"]["options"] == [8]
    assert ask(remaining={"1": 0})["status"] == "hold"
    assert ask(slot=1, turn_spends=1)["status"] == "hold"
    assert ask(slot=1, eligible=[])["status"] == "hold"
    for slot in range(1, 10):
        quote = ask(slot=slot)
        d = quote["decision"]
        assert d["count"] == slot and d["eligible"] == people and d["timed"]
        assert d["change"]["remaining_cycles"] == 600 and d["change"]["feet"] == 10
        assert "payment" not in quote
        for size in range(1, slot + 1):
            result = ask(slot=slot, targets=people[:size], confirmed=True)
            assert result["status"] == "proposal" and result["change"] == d["change"]
            assert (
                result["program"] == row["program"]
                and result["targets"] == people[:size]
            )
            assert result["payment"] == dict(slot=slot, spent=1, remaining=1)
        assert (
            ask(slot=slot, targets=people[: slot + 1], confirmed=True)["status"]
            == "invalid"
        )
    for changes in (
        dict(slot=0),
        dict(slot=10),
        dict(confirmed=False),
        dict(targets=[]),
        dict(targets=["outside"]),
        dict(targets=["1", "1"]),
        dict(answers=[]),
        dict(confirmed=1),
        dict(revision=0),
        dict(remaining={"2": 0, "1": 1}),
        dict(eligible=["0", "0"]),
        dict(change={"feet": 50}),
    ):
        assert (
            ask(**{**dict(slot=2, confirmed=True, targets=["0"]), **changes})["status"]
            == "invalid"
        )
    print("45 paid subsets across nine levels and invalid inputs passed")

    for grant in rows[1:]:
        request["action"] = grant["action"]
        expected = {
            "Darkvision": (2, 150, 4800, False),
            "True Seeing": (6, 120, 600, True),
        }
        level, feet, cycles, consume = expected[grant["name"]]
        assert ask()["decision"]["options"] == list(range(level, 10))
        for slot in range(level, 10):
            d = ask(slot=slot)["decision"]
            assert d["count"] == 1 and d["requires_willing"]
            assert d["material"] == (
                {"minimum_gp": 25, "consumed": True} if consume else None
            )
            ok = dict(
                slot=slot,
                targets=["1"],
                confirmed=True,
                willing=True,
                consume_material=consume,
            )
            result = ask(**ok)
            assert result["payment"] == dict(slot=slot, spent=1, remaining=1)
            assert result["change"] == d["change"]
            assert result["program"] == grant["program"]
            assert (
                result["change"]["feet"] == feet
                and result["change"]["remaining_cycles"] == cycles
            )
            for wrong in [
                dict(willing=False),
                dict(consume_material=not consume),
                dict(confirmed=False),
                dict(targets=["0", "1"]),
                dict(slot=level - 1),
                dict(willing=1),
                dict(change=d["change"]),
            ]:
                assert ask(**{**ok, **wrong})["status"] == "invalid"
        print(grant["name"], "all levels and invalid confirmations passed")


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
