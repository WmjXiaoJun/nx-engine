# Upstream Bevy CI workflows (inactive)

These files were part of the upstream Bevy v0.20.1 fork. This fork's active CI is `../workflows/nx.yml`
(core tests on Ubuntu/Windows, wasm32 check, Bevy integration crates, Studio mock smoke).

The upstream workflows are kept here for reference when syncing with Bevy, but intentionally moved
out of `.github/workflows/` so GitHub Actions does not run Bevy's release/CI/automation jobs on this
fork's pushes. To re-enable one, move it back and review its triggers/permissions first.
