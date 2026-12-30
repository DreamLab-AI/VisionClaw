# Withdrawn: `coanalysis-debian-1`

Registered on 30 December 2026 in commit `e2c678701`, changed once (`2609f95a8`), withdrawn the same day.
**No method was scored on the Debian collection, and no scoring line was logged.**

**Why.** One of its own checks failed before the freeze. The embedding model had to recover a planted signal in an invented
collection and came out undecided: gain +0.042, where text similarity had +0.173. The invented pages were in made-up words, which such a
model cannot read. With the common words replaced by real ones and the same links, the gain was +0.119 (99 % interval 0.094 to 0.144).
The fault was in the check, not in the model. Rather than change a registered check after seeing it fail, the owner chose to
start again with a better design.

**Also learnt.** Large batches of text stopped a shared model for a short time. On this collection 92 % of eligible pairs lost no text when wording was
removed, so the run would have tested that removal very little.

**What follows.** A new plan asks which links appear in the *next* release, so that nothing has to be hidden. It will have
its own registration. The withdrawn plan and code are in this branch's history, at `c724624cd`.
