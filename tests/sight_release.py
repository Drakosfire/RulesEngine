"""Drive scene queries through the same native worker used for paid casts."""

import json
import subprocess
import sys
from pathlib import Path


def check(worker, folder):
    grants = []
    for row in json.loads((folder / "saves.json").read_bytes())["timed"]:
        if row["name"] in {"Darkvision", "True Seeing"}:
            grants.append(
                dict(
                    id=row["name"],
                    action=row["action"],
                    program=row["program"],
                    recipient="C",
                    remaining_cycles=1,
                )
            )
    dark, true = sorted(grants, key=lambda g: g["id"])

    def read(distance, items):
        query = dict(distance_feet=distance, grants=items, recipient="C")
        print(json.dumps({"sight": query}), file=worker.stdin, flush=True)
        return json.loads(worker.stdout.readline())

    both = read(120, grants)
    assert both == read(120, list(reversed(grants)))
    a, b = "glossary_darkvision", "glossary_truesight"
    assert both["ranges"] == {a: 150, b: 120}
    assert both["within_range"][a] == dict(
        light_perception={"Darkness": "Dim Light", "Dim Light": "Bright Light"},
        darkness_colors="shades_of_gray",
    )
    assert both["within_range"][b] == dict(
        see_in_darkness=["normal", "magical"],
        see_invisible=["creature", "object"],
        visual_illusion_appearance="transparent",
        visual_illusion_save="automatic_success",
        discern_true_form=dict(
            subjects=["creature", "object"], requires_seen=True, transformation="magic"
        ),
        see_into_plane="ethereal",
    )
    for feet in [121, 150]:
        assert read(feet, grants)["within_range"] == {a: both["within_range"][a]}
    assert not read(151, grants)["within_range"]
    assert read(0, [*grants, dict(dark, id="other", remaining_cycles=4800)]) == both
    assert read(0, [dark, dict(true, remaining_cycles=0)]) == read(0, [dark])
    assert read(
        0, [dict(dark, recipient="other"), dict(true, remaining_cycles=0)]
    ) == read(0, [])
    for items in [
        [true, true],
        [dict(true, program=dark["program"])],
        [dict(true, remaining_cycles=601)],
        [dict(dark, feet=500)],
    ]:
        assert read(0, items)["status"] == "invalid"
    print("Sight scope, expiry, all consequences and tamper controls passed")


if __name__ == "__main__":
    with subprocess.Popen(
        [sys.argv[1], sys.argv[2], "--stdio"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    ) as worker:
        try:
            check(worker, Path(sys.argv[2]))
        finally:
            worker.stdin.close()
