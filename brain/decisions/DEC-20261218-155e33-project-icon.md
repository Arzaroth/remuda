# DEC-20261218-155e33 One project icon, served as the page favicon

**Kind** Rule

**Status** active

**Who** The maintainer committed the icon on branch feature/icon (d2b6b4e) and linked it at the root on branch chore/project-icons (1c0a58b).

**When** 2026-09-29

**What** `assets/remuda.svg` is the only icon: a plain SVG compiled into the binary and served at `/favicon.svg` without the token, shown in the README, and linked as `icon.svg` at the repository root (cited below by the pattern `icon.*`, since the checker resolves symlinks).

**Why** A plain SVG stays legible down to 16 px and keeps its edge on dark backgrounds. Compiling it in keeps the page inside the single binary. The reason for the root link is unknown beyond its commit subject.

**Where** `assets/remuda.svg` `icon.*` `src/serve.rs#ICON`

**Tests** `src/serve.rs` checks the page links the favicon and serves the icon. No test inspects the drawing.

**Evidence** Commit d2b6b4e on 2026-09-29 describes the drawing and its constraints. Commit 1c0a58b 'link the project icon at the root' on 2026-11-07. brain/architecture/web.md notes the favicon is served without the token and holds nothing secret.

**Revisit** If the page needs raster icons or a manifest.
