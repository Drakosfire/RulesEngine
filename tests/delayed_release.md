# H4 · Resolve a single later damage event

Replay with python tests/delayed_release.py WORKER RELEASE using the
RulesIngestion #187 export. This covers 24 attack and 18 two-target
save cases. The 34 obligations include 8 critical hits. A critical
asks the GM whether to double the later dice. The later event itself
is never another critical hit. Resistance, temporary HP and current
concentration are evaluated again. With zero HP the caller must supply
the prior life facts. Keep unsupported states pending for adjudication.

Use the attack event's delayed object or the save proposal's delayed
array. Persist each receipt with the original transaction. Arm only on
the recipient's next start and gate that recipient's end. Multiple
recipients have separate receipts. Do not base scheduling on net HP loss.

The host owns authorization, time, active instance membership, and
revision-checked commit. An identifier is deterministic and is not a
credential. Never trust a client-supplied obligation or snapshot. Fetch
both from saved state, include the current ledger, and bind any new table
facts to the replay. The worker checks the admitted rule and rebuilds
the receipt. No partial state is returned on a question or a hold.
Only commit a final proposal with the matching settled ID. Apply life,
end lost concentration and its dependents, and consume just that due
instance atomically. There is no payment on settlement. Restore the
obligation with the HP state on undo. Leave the clock alone on cancel.
