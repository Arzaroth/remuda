# DEC-20261222-997c43 Value offer split

**Kind** Rule

**Status** active

**Who** The maintainer proposed opening another window when the offer starts and ends, and approved doing that split in Value. Claude chose the two point limit, the unsplit fallback and what the offer parts are left out of.

**When** 2026-12-22

**What** Value cuts a Claude week at each end of a dated offer and counts the later part from the level the meter stood at. A rise of up to two points across the cut is shared by the rate on each side. A week opens at 0%, which counts as a reading. Past that, or with nothing known on one side, the week stays whole without a rate. Offer parts and unsplit weeks set no comparison, plan weight or model rate.

**Why** One percent buys about twice as much during the offer, so one rate for the week describes neither side. Splitting measures both without rescaling, so an account that was not eligible is still right. A guessed level would skew both parts.

**Where** `src/value.rs#OFFERS` `src/value.rs#apply_offers` `src/value.rs#level_at` `web/src/value.ts#usual` `web/src/components/Value.tsx`

**Tests** `src/value.rs#a_week_is_cut_where_an_offer_begins_and_where_it_ends` `src/value.rs#a_cut_no_reading_places_leaves_the_week_whole_and_without_a_rate` `web/src/value.test.ts`

**Evidence** [Holiday 2026 usage promotion](https://support.claude.com/en/articles/19096155-holiday-2026-usage-promotion), read on 2026-12-22, and [TokenGauge #135](https://github.com/Arzaroth/TokenGauge/pull/135) for the pace.

**Revisit** If the offer ends early, another one starts, or TokenGauge shares its table of offers or keeps samples longer.
