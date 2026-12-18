# DEC-20261218-e4e003 Edits to a file Claude Code also writes are compare-and-swap

**Kind** Rule

**Status** active

**Who** Raised as issue #4 in a review round; the maintainer committed the fix in 196a446. The repository does not record who reported the issue.

**When** 2026-09-28

**What** remuda renames its edit of `.claude.json` or `.credentials.json` into place only if the file still holds the bytes it read. The comparison is on content.

**Why** Claude Code rewrites these files without a lock remuda could take, so reading, editing and renaming would revert whatever it saved in between. Inode, size and mtime miss a same-length rewrite within one timestamp tick.

**Where** `crates/remuda-core/src/fsx.rs#write_private_if` `crates/remuda-core/src/fsx.rs#update_json` `crates/remuda-core/src/fsx.rs#remove_json_if`

**Tests** `crates/remuda-core/src/fsx.rs#an_update_never_reverts_what_another_writer_just_saved` `crates/remuda-core/src/fsx.rs#a_read_caught_halfway_through_another_write_is_retried` `crates/remuda-core/src/fsx.rs#a_file_is_removed_only_while_it_holds_what_was_read`

**Evidence** Retired register entry of the same name (01286a1, 2026-09-28). Commit 196a446 closes issue #4.

**Revisit** If Claude Code adopts a lock file remuda can take.
