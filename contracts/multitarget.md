# One simultaneous occurrence · controls only

Use the multitarget binary with a private policy directory, damage artifact,
event JSON and the complete set of admitted lifecycle program paths. See
RulesIngestion scripts/multitarget_replay.py for the calling example.

The host supplies a trusted combat_interactions_v1 digest and snapshot,
qualified target IDs, matching scopes and base bonuses, initial DC,
shared damage faces, prior ledger, prior spell histories and repeat DCs.
IDs and faces belong to one occurrence. The digest detects drift only.
An authoritative host must check revision, scope, history and ledger.
The policy binds damage programs directly, replacing only the original
single damage pin. Subscription, allocation and life pins still apply.

Review the Rust module in this order.

1. Admission, history_check and membership verify credentials of the
   programs, bind owners and recipients, then select per recipient.
2. Evaluate collects all initial saves against the starting snapshot.
   Session.ask reuses the interaction operator for every stage. Return
   accumulated answers keyed by stage, with the exact request digest.
3. Reuse defense selection and Life.resolve on private candidates.
   Freeze terminal losses before maintenance. A conflict between
   pending holders requires adjudication. Reconstruct each subsequent
   wave from the original occurrence. A repeat uses its trigger's
   advantage and the current general save contributions.
4. Session.finish withholds the entire proposal until settlement.
   Only the settled event contains HP, effect frames and a ledger.
   The ended set also identifies lost modifier casts. The report
   records pre-answer decisions. It is not an instruction to roll again.

This slice covers reviewed memberships, actors starting above zero
and the pinned lifecycle histories. Unsupported timing, suppressed
lifecycle triggers and missing facts may stop resolution. Correct the
facts and restart in those cases. No spatial inference, spend or writes.
