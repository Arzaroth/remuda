# DEC-20261218-59115b The page edits the config the user edits by hand

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/config (a847a06, eeb921a). The commits do not say who first proposed it.

**When** 2026-10-21

**What** A page save rewrites only the values that changed in `config.toml` and keeps every comment. It is saved against the version the page read, the digest of the file's bytes, and a hand edit made while the page was open is refused rather than overwritten.

**Why** `config.toml` is written by the page and by the user's editor, so serialising the config afresh would drop the user's comments and layout, and a blind save would overwrite a concurrent hand edit.

**Where** `src/config.rs#save` `src/config.rs#version` `src/serve.rs#App.check_save` `web/src/config.ts`

**Tests** `src/config.rs#a_write_against_an_old_version_is_refused` `src/config.rs#a_write_keeps_the_comments_around_what_it_did_not_change` `src/config.rs#moved_rules_keep_their_comments_and_order` `web/src/config.test.ts`

**Evidence** Retired register entry of the same name, added in eeb921a on 2026-10-21. `toml_edit` arrived in a847a06 the same day.

**Revisit** If the config moves to a format without comment-preserving editing.
