"""Replay the grant, including choice invalidation, against an exported worker."""

import json
import subprocess
import sys
from pathlib import Path


def run(worker, folder):
    def ask(**data):
        print(json.dumps({"save_quote": data}), file=worker.stdin, flush=True)
        return json.loads(worker.stdout.readline())

    (row,) = json.loads((folder / "saves.json").read_bytes())["temporary"]
    assert row["name"] == "False Life"
    base = dict(
        action=row["action"],
        actor="x",
        cast="c",
        revision=1,
        turn_spends=0,
        caps={"1": 4, "2": 3, "3": 2},
        remaining={"1": 2, "2": 2, "3": 1},
        hp=20,
        maximum=20,
        answers=[],
    )
    assert ask(**base)["decision"]["options"] == [1, 2, 3]
    assert ask(**dict(base, turn_spends=1))["status"] == "hold"
    assert ask(**dict(base, remaining={"1": 0}))["status"] == "hold"
    for slot in [1, 2, 3]:
        offer = 9 + 5 * (slot - 1)
        for old in [0, 1, offer, 30]:
            data = dict(base, slot=slot, temporary=old)
            q = ask(**data)
            assert q["program"] == row["program"]
            assert q["decision"]["count"] == 2 and q["decision"]["sides"] == 4
            first = dict(request=q["request"], value=dict(faces=[1, 4]))
            data.update(confirmed=True, answers=[first])
            assert ask(**dict(data, hp=0))["status"] == "invalid"
            assert ask(**dict(data, revision=2))["status"] == "invalid"
            assert ask(**dict(data, confirmed=False))["status"] == "invalid"
            result = ask(**data)
            if old:
                assert result["decision"] == dict(
                    kind="replacement",
                    options=["keep_old", "take_new"],
                    current=old,
                    offer=offer,
                )
            for choice in ["take_new", "keep_old"] if old else ["take_new"]:
                if old:
                    response = dict(request=result["request"], value=choice)
                    data["answers"] = [first, response]
                    assert (
                        ask(
                            **dict(
                                data,
                                answers=[
                                    dict(first, value=dict(faces=[4, 1])),
                                    response,
                                ],
                            )
                        )["status"]
                        == "invalid"
                    )
                out = ask(**data)
                assert out == ask(**data) and out["status"] == "proposal"
                assert out["target"] == "x" and out["choice"] == choice
                assert out["temporary"] == (offer if choice == "take_new" else old)
                assert out["payment"] == dict(
                    slot=slot, spent=1, remaining=base["remaining"][str(slot)] - 1
                )
    print(
        "21 grant outcomes, including equal amounts and keeping a smaller buffer, passed"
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
