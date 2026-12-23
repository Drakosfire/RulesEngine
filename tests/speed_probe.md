# H4 · Additive Speed controls

Reproduce [RulesIngestion #196](https://github.com/Drakosfire/RulesIngestion/pull/196)
using the elapsed_speed README. Keep its exact output private. The pin
covers the entire comparison, including the source graph digest, signed
amounts, slot terms and validated overlap policy.

    cargo build --offline --locked --features controls --bin speed-probe
    python tests/speed_probe.py "${CARGO_TARGET_DIR:-target}/debug/speed-probe" FILE

This read-only control accepts previously qualified casts on one trusted
branch. The host supplies distinct ordered event ticks, seconds since
the same epoch, last observed turn starts, original recipients and
ended recipients, and unmodified movement rates in feet. A missing
movement mode is never granted. A host must not substitute current
displayed speed, initiative rolls, real clock time or a count of global
round boundaries. Rebuild from the same branch on Back.

Use the existing selector after filtering by each contribution's own
clock. Equal amounts favor the newest active copy, even from a different
caster. Preserve suppressed casts so that ending a newer effect can
restore an older one. Distinct contributions add before flooring at zero.
No multiplier, speed replacement, immobilization, immunity, spatial
eligibility, live payment, cross-encounter expiry or cast authorization.
