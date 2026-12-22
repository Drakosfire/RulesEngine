# H4 · Reviewed decision contract

This offline reference extends the exact artifact verifier and pure evaluation
pattern from [RLH-11 at 5336588](https://github.com/Drakosfire/RulesEngine/blob/53365881c127885ab56a4e1c5d3aee76fd3e52cb/src/lib.rs).
The v1 witness embeds one occupancy artifact and a fixed placement predicate.
It cannot bind multiple grants or consume a declared formula. Its tests,
v1 artifact and pending draft remain separate. Do not grant new operations
to v1. This crate implements the v2 decision path, with the CLI outside
the pure evaluator. No World integration.

## Admission

[Compiler](https://github.com/Drakosfire/RulesIngestion/pull/95) ·
[Graph bindings and review](https://github.com/Drakosfire/DungeonOverMind/pull/215)

The default build admits exactly one externally pinned development artifact.
Canonical form uses UTF-8, sorted keys, compact JSON and integers. The
digest omits canonical_sha256. A self-reported digest, approval label or
rehashed edit cannot enroll an artifact. The pin covers every operation,
field, link, source reference, declared input and approval. A successor
requires fresh review and an explicit pin update. The controls feature
adds a separate validator for six synthetic fixtures for regression only.
Never enable that feature for serving.

## Execution

Supply the artifact path and a JSON array file of requests. Each request
contains ruleset_id and facts. Read types and operation order come from
the accepted artifact. Caller facts include actor, target, action and an
optional selection (explicit null enumerates grants). IDs are opaque.
Other inputs are typed per instruction. Tables and maps are prefetched.
No branch inspects the name of a spell, grant, book, class or character.

Each grant contains at most 128 ordered instructions. @ reads a fact,
$ a pre-resolved field and % an earlier result. Literals are typed JSON.
Equality, order, closed intervals, membership, exact distinct subsets,
Boolean operations, named flag tests, column selection, key and unique
interval lookup, copy and checked integer addition are pure. Unknown
operands or operations stop the affected route. No implicit conversion,
text parsing, graph traversal, rolling or state mutation occurs.

The outputs within_profile and consistent guard applicable scope and
input consistency. Access and availability qualify independent options.
An option reports the chosen source ability and threshold. Only the
selected, eligible grant with a true encounter gate produces a request
for the recipient's save ability. A suppressed request is not a roll
outcome. Each trace includes its exact inputs, instruction operands,
intermediate values, bindings, source unit references and digest.
Treat these traces as private character data.

## Verification

Run cargo test --locked --all-features and cargo clippy --locked
--all-targets --all-features -- -D warnings. For the paired end-to-end
run, build cargo build --locked and cargo build --locked --release
--features controls. Give the debug and release executables to the
[H4 replay](https://github.com/Drakosfire/RulesIngestion/blob/main/evals/semantic_lifting/srd_effects/H4.md).
The original occupancy control can be replayed independently at 5336588
using cargo test --locked and python3 -m unittest discover -s tests.
