# DEC-20261218-614653 A usage share turns amber at 70% and red at 90%

**Kind** Rule

**Status** active

**Who** The maintainer committed the thresholds with the redesigned page (4feb65c). The commits do not say who chose the values.

**When** 2026-09-29

**What** A meter or figure for a usage share is drawn in the warning tone from 70% used and in the bad tone from 90%.

**Why** The tones warn before a window runs out. The reason for these exact thresholds is unknown; 4feb65c introduced them without comment.

**Where** `web/src/format.ts#usedTone` `web/src/components/Meter.tsx#Meter`

**Tests** `web/src/format.test.ts` covers the formatting helpers the meters use.

**Evidence** 4feb65c (2026-09-29) added usedTone with the same thresholds to the hand-written page; d26ee0e (2026-10-08) carried it into web/src/format.ts.

**Revisit** If TokenGauge's tones and these drift apart.
