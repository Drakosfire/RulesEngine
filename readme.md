# DungeonMind RuleEngine

**DungeonMind RuleEngine** is a deterministic, replayable rules and world-state engine designed for turn-based tabletop role‑playing games (TTRPGs).

It is not a Virtual Tabletop.
It is not a narrative engine.
It is not a convenience framework.

It is a **kernel**: a minimal, authoritative system for evolving world state under formalized rules, with strong guarantees around determinism, replay, and auditability.

---

## What This Is

DungeonMind RuleEngine provides:

- A **minimal authoritative world model** (facts only)
- A **deterministic rule evaluation pipeline**
- A **frame-based time model** suitable for turn-based play
- **Replay, rollback, and divergence detection** as first‑class capabilities
- A strict separation between **authority** and **interpretation**

Everything else (UI, VTTs, AI narration, analytics, testing tools) lives **outside** the kernel and integrates through explicit surfaces.

---

## What This Is Not

DungeonMind RuleEngine explicitly does **not**:

- Render maps or tokens
- Manage chat, players, or sessions
- Interpret natural language rules
- Decide story outcomes or narrative pacing
- Optimize for convenience over correctness

If you are looking for a VTT or a content generator, this is not that.

---

## Core Design Principles

1. **Authority Is Facts Only**  
   Store the lightest possible facts. Derive everything else.

2. **Determinism Is Mandatory**  
   Identical inputs must produce identical outputs, byte‑for‑byte.

3. **Rules Are Pure**  
   Rule execution is a pure function of explicit inputs.

4. **Time Is Discrete**  
   World evolution happens in immutable frames.

5. **Replay Is Trust**  
   If it cannot be replayed, it cannot be trusted.

---

## High‑Level Architecture

```
External Systems (VTTs, AI, Tools)
            ↓
     Integration Surfaces
            ↓
   ┌─────────────────────┐
   │ DungeonMind Kernel  │
   │  • World State      │
   │  • Rule Evaluation  │
   │  • Frame History    │
   └─────────────────────┘
            ↓
        Projections
 (VTT views, narrative, logs)
```

The kernel is authoritative.
Everything else observes.

---

## Repository Structure

```text
world-engine/
├── kernel/
│   ├── WORLD_KERNEL_CONTRACT.md
│   ├── WORLD_KERNEL_INVARIANTS.md
│
├── rules/
│   ├── RULE_EVALUATION_PIPELINE.md
│   ├── RULE_AUTHORING_CONSTRAINTS.md
│   └── FRAME_AND_SCENE_MODEL.md
│
├── projections/
│   ├── PROJECTION_CONTRACT.md
│   └── STANDARD_PROJECTIONS_CATALOG.md
│
├── integration/
│   ├── INTEGRATION_SURFACES.md
│   └── RUST_RUNTIME_PROFILE.md
│
└── system/
    ├── DETERMINISM_AND_REPLAY_MODEL.md
    └── NON_GOALS_AND_FORBIDDEN_DESIGNS.md
```

This repository is a **systems specification**, not an application.

---

## Intended Use Cases

DungeonMind RuleEngine is designed for:

- Deterministic TTRPG simulation
- Rules engines backing VTTs
- AI‑assisted GM tools that must remain auditable
- Automated testing and balance analysis
- Replayable campaign state tracking

It is especially suited for:
- turn‑based combat
- phase‑based encounters
- structured exploration
- rules‑heavy or homebrew systems

---

## Language and Implementation

The reference implementation targets **Rust**.

Rust is used as an enforcement tool to:
- prevent accidental nondeterminism
- constrain memory and mutation
- protect the hot evaluation loop

Rust is a means, not an ideology.

---

## Project Philosophy

DungeonMind RuleEngine is intentionally:
- strict
- opinionated
- limited

These limits are what make it reliable.

The engine would rather reject a feature than accept a lie.

---

## Status

This repository currently contains:
- a complete architectural specification
- system contracts and invariants

Implementation is expected to follow these documents exactly.

Breaking changes require versioning.

---

## Guiding Rule

> Store the lightest facts you can.  
> Derive everything else.

If a proposal weakens determinism, replay, or authority boundaries, it does not belong here.

---

## License

TBD


### H4 attack control

Build with `cargo build --release --locked --features controls --bin attacks`.
Run `attacks DIRECTORY TRIAL.json` with the private output of RulesIngestion
#128. Review from the attack pin through the shared Session, Growth and
Composition operations into Life, then the updated private roster. The control
is isolated from default builds. Each request binds the entire input and
prior replies. Only a completed proposal can be considered for application.

A trusted adapter owns the reviewed grant, actor facts, legal slot inventory,
creature scope, eligibility, situational flags, attack order and occurrence
ledger. The eligible map supplies fixed circumstances per recipient. Do not
use this control if circumstances require a new ruling between rolls.
A repeated target at zero HP holds for further life-state facts. The host
must atomically check revision, resource and cast identity before any future
write. A digest binds a transcript and cannot authenticate the host.

For H5 the trusted host can run `attacks DIRECTORY --stdio` over private
pipes. Send one bounded JSON request per line and read one response before
sending the next. Destroy the worker on timeout or framing failure.
No request or actor state persists across lines. The host selects the
approved cantrip cohort and may explicitly classify a maintained effect
as contributing no modifiers with `reviewed:maintenance-only` and empty
targets. Preserve its actual identity and source for concentration loss.
Never use that ruling as a default for unknown effects.

### Offline H4 composition probe

Only available under the controls feature. Build with
`cargo build --features controls --bin composition-probe`. RulesIngestion
scripts/composition_study.py owns admission and replay. Its driver supplies
an independent SHA-256 of the canonical program map and a trusted directory
of pinned allocation, life and subscription artifacts. This is a research
probe for trusted compiler output, never an endpoint for untrusted rules.
The digest checks transport integrity, not production authorization.

Review src/lifecycle/subscriptions/life/composition.rs in order of funding,
range and stabilization, active grant and interception events, then ordered
attack and save proposals. The probe reuses existing reaction eligibility,
slot options, natural face resolution, mitigation and life transitions.
The snapshot supplies adjudicated eligibility, components, legal recipients,
effective AC, modified save totals and qualified event order. Damage returns
allocation and life results for downstream consumers. Intercepts propose
replacements to the host before commit. The host owns event consumption,
other subscriptions and persistence. No scheduler, automatic geometry,
production admission or write authority. Unknown ordering must hold.
Run `cargo test --features controls` and the five cross-repo control cases.

### Progression coordinates

When the approved progression.json from the RulesIngestion rank comparison
is present, the existing attacks worker accepts an optional rank lookup.
The file pin admits the complete program before the first request.
Missing programs leave all previous calls unchanged. A different artifact
at that path refuses startup.

Send one aggregate threshold question or an ordered set of named ranks
with an independently supplied total. For example

```json
{"rank_lookup":{"points":6500}}
{"rank_lookup":{"ranks":[["bard",4],["fighter",2]],"total":6}}
```

The first reply supplies the last attained threshold and bonus with
empty tracks. The second carries the aggregate values and the two local
rows. Printed blanks remain null. These coordinates cannot authorize
a character build, prepare a spell, choose a subclass or spend a resource.
A client must bind the applicable rules and sheet revision separately.

With a program carrying source limits, add `"allowances":true` to the
rank request. Each returned key identifies a separate resource source,
with its owner, column and capacity. Before the award rank the source
is absent. Equal labels can have different limits. Never initialize a
balance or infer permission to spend from this query.

### Training at first entry

The optional `joining.json` from RulesIngestion #514 depends on the
sealed training grants. With that file, a `training_grants` request
may carry the same `path` as the elective comparison. Supply ranks,
order and branch selections together. Keep the first owner in core
and omit the singular branch. Existing single-track calls are unchanged.

Each returned award ID uses its source, the earned level (zero for
origin) and an elective witness when applicable. The host supplies
only decisions. Fixed grants appear in the result without a prompt.
Training at an earned level is available before upgrades at that
level. A return does not repeat a joining grant. Insufficient eligible
choices yield a pending question without a subtotal. This comparison
does not qualify the entry or authorize advancement.

### Read-only instance capacity

The controls worker accepts `instance_limits` when the optional
instance_limits.json artifact and its exact progression and recipient
inputs are present. [Compiled terms](https://github.com/Drakosfire/RulesIngestion/pull/552)
bind the rule and definition evidence. Supply actor, source and
candidate instance, ranks, total, branches and recipient facts as for
the corresponding readers. Supply active as a list of objects with
instance and source, and complete as a Boolean. All observations must
refer to one actor at one instant. The host owns that correspondence.

Read recipient and capacity independently. Available means space only.
An incomplete list can prove a limit has been reached. It cannot prove
a slot is free. An unresolved relevant branch leaves the total unknown.
Duplicate identities, conflicting definitions and unknown active sources
invalidate the request. Never use this response to grant a benefit,
infer possession or begin a bond. There is no mutation here.

### Observed instance intervals

When instance_lifecycle.json and its matching capacity inputs are
present, send one instance_lifecycle observation with a snapshot in
the instance_limits format. The worker recomputes capacity and
recipient evidence. It returns that snapshot decision and a proposed
begin, end, retain, already_active, blocked, unspecified or unknown.
See [the evidence contract](https://github.com/Drakosfire/RulesIngestion/pull/554).

The host attests one instant. For begin or release provide the named
rest and clock, actor, focus IDs, starting points, qualifying activity,
minutes and all interruptions during the interval. Begin also needs
continuous contact and whether the interval was used for inspection.
The host must verify interval identity, history and custody. For
observe or release the exact instance must already be active.
Separation is an observed minimum distance in whole feet over a
continuous span in minutes. Never add discontinuous spans or round
observations. Supply null if the observation is unavailable.
A replacement is an established event by another actor for this
instance. An empty list means observed absence. Voluntary release
requires a known block state. One substantiated mandatory exit is
sufficient. Concurrent reasons are not an ordered history.
The worker does not write a bond, grant any benefit or commit a
transfer. It cannot authenticate observations or settle conflicting
snapshots across actors.
