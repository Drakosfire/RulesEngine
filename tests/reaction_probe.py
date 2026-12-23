"""Offline controls. Pass the frozen binary and the gated revision 34 output."""

import hashlib
import json
import subprocess
import sys
import tempfile
from copy import deepcopy
from pathlib import Path


def canonical(value):
    return json.dumps(
        value, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode()


def seal(query):
    query["snapshot"]["open_event_digest"] = hashlib.sha256(
        canonical(query["event"])
    ).hexdigest()
    return query


def fixture(action, trigger):
    return seal(
        dict(
            grant=dict(
                actor="reactor",
                action=action,
                usage="spell_slots",
                level=1,
                pools={"1": 2, "2": 1},
            ),
            event=dict(id="unique", turn_start=10, revision=5, trigger=trigger),
            sight=dict(creature="other", visible=True, distance_feet=60),
            snapshot=dict(
                actor="reactor",
                creatures=["reactor", "other", "third"],
                revision=5,
                cursor=12,
                processed=12,
                own_start=6,
                turn_start=10,
                last_reaction=4,
                last_slot=9,
                can_react=True,
                resolved=[],
                authorized_pools=["1", "2"],
                remaining={"1": 1, "2": 0},
            ),
        )
    )


def run(binary, result, directory):
    artifact = directory / "artifact"
    query = directory / "query"
    program = json.loads(result.read_bytes())["windows"]
    artifact.write_bytes(canonical(program))

    def ask(data, reject=False):
        query.write_bytes(canonical(data))
        p = subprocess.run([binary, artifact, query], text=True, capture_output=True)
        if reject:
            assert p.returncode and "Invalid" in p.stderr and not p.stdout, p
            return
        assert p.returncode == 0, p.stderr
        reply = json.loads(p.stdout)
        assert not {"payment", "events", "advance", "proposal"} & reply.keys()
        return reply

    def case(data, expected, **fields):
        trial = deepcopy(data)
        for name, value in fields.items():
            group, key = name.split("__")
            trial[group][key] = value
        reply = ask(trial)
        assert reply["status"] == expected, (trial, reply)
        if expected == "eligible":
            assert reply["levels"] == [1] and reply["actor"] == "reactor"
        else:
            assert "levels" not in reply
        return reply

    damage = fixture(
        "spell_hellish_rebuke",
        dict(kind="damage_taken", source="other", recipient="reactor", taken=1),
    )
    fall = fixture("spell_feather_fall", dict(kind="fall", subject="other"))
    for trial in (damage, fall):
        first = case(trial, "eligible")
        assert first["participant"] == "other" and first == ask(trial)
        for key, value in [
            ("revision", 6),
            ("turn_start", 11),
            ("cursor", 11),
            ("can_react", False),
            ("last_reaction", 6),
            ("last_reaction", 9),
            ("last_slot", 10),
            ("authorized_pools", []),
            ("remaining", {"1": 0, "2": 0}),
            ("resolved", ["unique"]),
            ("creatures", ["reactor"]),
            ("open_event_digest", "other"),
        ]:
            case(trial, "hold", **{"snapshot__" + key: value})
        case(trial, "hold", sight__visible=False)
        case(trial, "hold", sight__creature="third")
        case(trial, "hold", sight__distance_feet=61)
        case(dict(trial, sight=None), "hold")
        # A different actor's turn clears slot spend but does not refresh reaction.
        later = deepcopy(trial)
        later["event"].update(id="new", revision=6, turn_start=13)
        later["snapshot"].update(
            revision=6,
            turn_start=13,
            processed=14,
            cursor=14,
            last_slot=12,
            last_reaction=12,
        )
        case(seal(later), "hold")
        case(later, "eligible", snapshot__own_start=13)
        case(later, "hold", snapshot__own_start=13, snapshot__last_slot=13)
        altered = deepcopy(trial)
        altered["event"]["trigger"]["ghost"] = 1
        ask(altered, reject=True)
        print(
            first["action"], "clock, resource, freshness and visibility checks passed"
        )

    for changes in (dict(taken=0), dict(recipient="third"), dict(source="third")):
        trial = deepcopy(damage)
        trial["event"]["trigger"].update(changes)
        case(seal(trial), "hold")
    changed = deepcopy(damage)
    changed["event"]["trigger"]["source"] = "third"
    changed["sight"]["creature"] = "third"
    case(changed, "hold")
    case(fall, "hold", grant__action=damage["grant"]["action"])
    own = deepcopy(fall)
    own["event"]["trigger"]["subject"] = "reactor"
    own.pop("sight")
    assert case(seal(own), "eligible")["participant"] == "reactor"
    case(own, "hold", snapshot__can_react=False)
    for action in ("spell_counterspell", "spell_shield"):
        ask(dict(fall, grant=dict(fall["grant"], action=action)), reject=True)
    program["decision"]["routes"][0]["steps"][0]["price"] = 0
    artifact.write_bytes(canonical(program))
    ask(fall, reject=True)
    print("Self exception, mismatched events, excluded interrupts and tampering passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        run(sys.argv[1], Path(sys.argv[2]), Path(d))
