# H4 · one simultaneous save event

The controls feature exposes damage::admit and the damage-replay binary.
Build with cargo build --locked --release --features controls. Pass the
canonical artifact from [RulesIngestion](https://github.com/Drakosfire/RulesIngestion/pull/109)
and a JSON batch as two file arguments. Only the three reviewed digests in
src/damage.in pass the existing canonical envelope verifier. These pins
do not extend validate_artifact or the existing initial or lifecycle pins.

A batch contains ledger (already handled cast IDs) and casts. Each cast
requires a stable unique id, action and ruleset matching the artifact,
level (a single slot or character key with the level number), targets
(distinct IDs), saves (one target and boolean success per ID) and faces
(one flat array of individual die values shared across the event).
The caller certifies a legal casting, simultaneous event and complete
roster, including any voluntary or automatic save outcome. A single
target is legal in an area. The evaluator checks the selected progression,
pool size, faces, cardinality, identities and one outcome per recipient.
Roll once, apply each success policy to the original total and never
round each die individually. Zero is an amount, not a damage trigger.

Output contains proposals and the updated ledger. Each proposal reports
the cast, artifact digest, ability, damage type, total and amounts keyed
by recipient. This is before mitigation and HP changes. The library
inserts into a caller-owned candidate ledger only after all checks for
that cast. The binary emits no batch on error. Replay protection across
calls requires an authoritative ledger, stable IDs and atomic persistence
with the effects. Concurrent transactions, world writes, rolling, DCs,
reactions, mitigation and concentration consequences are outside scope.
