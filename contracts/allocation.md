# H4 · one typed damage event

Build the controls feature and run allocation-replay with the policy,
a [save program](save-damage.md) and a JSON batch. Both program digests
must pass separate allowlists. The [allocation compiler](https://github.com/Drakosfire/RulesIngestion/pull/112)
joins the previous spell controls to their common policy. An isolated
--fixtures argument in place of the spell tests the allocation boundary
on reviewed raw amounts. It cannot produce a committed cast or ledger.

The batch contains ledger and events. Each event supplies one cast as in
the save contract and states covering its exact recipient set. Each state
supplies target, hp, maximum (positive), temporary, defenses and adjustments.
A defense specifies source, kind (resistance, vulnerability or immunity)
and damage_type. Use the exact case-sensitive damage keys of the pinned
programs. Supply active grants only. Sources are stable identifiers, not
proof that the grant applies. Repeated identical triples are invalid.
Distinct grants are retained for explanation but capped by category.

Adjustments are ordered caller-qualified post-save changes, each an add
(signed integer) or multiply (unsigned integer) object. Supply empty
lists explicitly. The caller is responsible for applicability and order.
A save preventing the damage has no amount to modify. Immunity overrides
the amount without asserting an ordering among general adjustments.
Ordinary arithmetic checks overflow and clamps the adjusted total before
resistance. Integer division rounds down on the nonnegative amount.

The result preserves the input state, matched source IDs, incoming amount,
intermediate amounts where applicable, reason, taken, absorbed, lost,
remaining temporary and actual HP, excess, dropped and already_zero_hit.
The last flag means positive damage received while already at zero. It
does not adjudicate damage triggers. Holds identify potentially relevant
source alternatives. If both are present, settle the trigger first.
Do not infer death, concentration, or damage-trigger events from HP loss.
A numeric zero, an immune recipient and a save preventing damage have
distinct reasons. A zero maximum is outside this allocation profile.

The library stages the ledger on a copy and publishes it only after all
recipients validate. The CLI emits the entire batch or no proposals.
The caller supplies current, consistent snapshots for each event and
atomically persists the resulting ledger and state changes. This tool
does not chain encounter snapshots, mutate HP, or protect against stale
or concurrent writes. One damage type per cast, no mixed-type ordering.
