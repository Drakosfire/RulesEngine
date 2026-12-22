# H4 · damage subscriptions

The controls-only concentration-replay adapter takes a subscription
program, [allocation](allocation.md) policy, damage program, input JSON
and one or more [effect](effect-lifecycle.md) programs. Use --fixtures
instead of a damage program only for isolated raw amount replays.
Every program requires its own reviewed digest. A subscription also
binds the allocation and effect digests. No production admission changes.

## One simultaneous occurrence

Input has request, cast and states. The last two follow the allocation
contract. Fixture input instead has request and hit (source, kind,
incoming and state). Request supplies tick, effects, terminal, answers
and ledger. Effects are qualified prior lifecycle histories. Use one
per cast, at most 32, one active maintained source per holder. Preserve
prior ticks, external conditions and already settled external effects.
The damage tick must be later than all input histories.

The host supplies terminal facts per damaged actor when established
independently. Supported facts are unconscious_at_zero, dead and
incapacitated. Zero HP without a qualified terminal fact requires a ruling
for the holder. No threshold or death rule runs here. An independent
termination records the hypothetical DC and unspecified ordering without
prompting a roll that cannot change maintenance. Numeric zero requires
adjudication for an affected subscription. Immunity and a save for none
are separate non-triggers. Prior HP allocation holds remain visible.

## Resuming and applying

Start with an empty answers array. For each pending ID append an object
with id and answer. A maintenance answer has a signed integer total. A
recipient repeat answer has boolean success after the indicated roll.
Replay from the identical original snapshot with accumulated answers.
The prompt binds source, tick, allocation, effect histories, terminal
facts, cast, actor and question. No effect observes an intermediate write.
When maintenance and a repeat compete within one cast, ask for maintenance
first and offer at most one dependent decision at a time. This is a
scheduling choice. Independent casts may have simultaneous prompts.
An automatic wake stays local. Ending maintenance releases the cast's
owned grants and subscriptions, preserving retained and external grants.

Only a settled proposal advances the ledger. Never apply a provisional
allocation or persist a partial frame. The host must commit the final
ledger, allocation and effects atomically against the same snapshot.
A committed source ID cannot be applied again with that ledger. This is
one occurrence, without storage, cross-tick scheduling, random rolls,
concurrent write protection or automatic feature discovery. Supply only
qualified standard damage subscriptions. Do not submit exempt casts as
ordinary ones. A hold is an unresolved ruling, never a guessed outcome.
