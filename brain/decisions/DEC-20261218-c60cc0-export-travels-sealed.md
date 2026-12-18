# DEC-20261218-c60cc0 The export bundle travels sealed, its code and passphrase off the command line

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/export with a Claude co-author (b0baf70). The commits do not say who first proposed it.

**When** 2026-11-10

**What** The bundle goes through wyrmyon or magic-wormhole, whichever is on PATH, from a private 0700 directory removed afterwards, with the terminal attached so the tool prints and reads the code itself. Given a file, it is sealed in age's scrypt format under a passphrase typed twice at /dev/tty with echo off, or read from the first line of a passphrase file; the terminal is restored even on a signal, and the file is created 0600 and never written over. Without a file and without a wormhole client, export refuses.

**Why** The wormhole seals the transfer end to end under the code, and the code never reaches a command line or remuda. An age file opens with `age -d` too.

**Where** `src/seal.rs#seal` `src/seal.rs#open` `src/seal.rs#passphrase` `src/seal.rs#read_hidden` `src/export.rs#Via` `src/export.rs#Private` `src/export.rs#write_new_private`

**Tests** `src/seal.rs#what_is_sealed_opens_with_its_passphrase_only` `src/seal.rs#a_passphrase_file_gives_its_first_line` `src/seal.rs#the_terminal_echoes_again_once_the_passphrase_is_read` `src/export.rs#a_wormhole_client_sends_the_file_and_receives_into_the_place_given` `src/export.rs#a_sealed_file_is_never_written_over`

**Evidence** Commit b0baf70 on 2026-11-10. brain/features/another-machine.md, How it travels.

**Revisit** If neither wormhole client is maintained, or age's format changes.

**Alternatives** The commits record none beyond the two transports offered. An unsealed file is not offered.

**Consequences** A machine without a wormhole client needs a passphrase-sealed file carried by other means.
