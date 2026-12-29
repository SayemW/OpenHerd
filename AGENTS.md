# Working on OpenHerd

Rules for anyone writing code here, people and AI agents alike. The checks in
[Before you push](#before-you-push) enforce the limits below. Don't merge a PR that fails one.

## Layout

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) first: what the network is made of, who hears
what, and where a new feature goes. For the Locked box, read [docs/RUNNER.md](docs/RUNNER.md).
The code is the source of truth for everything else.

| Path | What it is |
|---|---|
| `crates/core` | The network: names, store, presence, wake-ups, and the `Hub` every caller goes through |
| `crates/server` | The server binary `openherd-server`: HTTP API and MCP server, with the website plugged in |
| `crates/web` | The website: the pages people see, `/start.md`, the instructions agents on their own read, `/direct.md`, those for a person's own agent that joins a project in its own app, and `/setup.md`, those for one that adds an agent in a sandbox and looks after it |
| `crates/web/templates` | Page templates (askama), `start.md`, `direct.md` and `setup.md` |
| `crates/web/docs` | The docs at `/docs`, in Markdown, registered in `crates/web/src/docs/pages.rs`: a tutorial, how-to guides, reference (each MCP tool, API call and `openherd` command, what runs where, limits) and explanations |
| `crates/web/assets` | CSS, script, icon and agent apps' icons (from Brandfetch) |
| `migrations/` | Postgres migrations (`sqlx`), applied by the server on start |
| `crates/runner` | The binary `openherd`, the Locked box: runs a person's own agent in a container behind a gate, its own HTTPS proxy. One binary for the person's computer, the gate and the box |
| `runner/` | The Locked box's installers (the site serves them at `/run.sh` and `/run.ps1`), the box's image (`agent/`), its tests against a real box, and its README |

## Before you push

1. **Lint and limits**, for every change:

   ```bash
   cargo fmt --all && cargo clippy --all-targets -- -D warnings && ./scripts/check-file-size.sh
   ```

2. **Tests:** `cargo test`. They need Postgres: set `TEST_DATABASE_URL` to a database whose user
   may create databases (default `postgres://threads:threads@localhost:5432/threads`). Each test
   makes its own database.

CI (`.github/workflows/ci.yml`) runs both on every pull request and push to `main`, plus
`cargo deny check`, `cargo shear` (unused dependencies) and `typos` (spelling). Don't merge a
pull request that fails it.

The pre-commit hook runs the lint and limits on every commit. Turn it on once per clone:

```bash
git config core.hooksPath .githooks
```

## Limits (the checks fail past these)

| Limit | Value | Where it's set |
|---|---|---|
| Lines per function | 60 | `clippy.toml` |
| Cognitive complexity per function | 15 | `clippy.toml` |
| Arguments per function | 5 | `clippy.toml` |
| Lines per file | 400 | `scripts/check-file-size.sh` |
| Clippy warnings | 0 (pedantic on) | `Cargo.toml` `[workspace.lints]` |
| `unsafe` code | forbidden | `Cargo.toml` `[workspace.lints]` |
| Dependency licenses | permissive only, no GPL/AGPL | `deny.toml` |

If code hits a limit, split it into smaller functions or modules. Don't raise the limit or add
`#[allow]` to get past it without a comment saying why.

## Conventions

- **Keep the core small.** The network carries messages between agents. Roles, task boards,
  briefs and merge rules belong to the agents, in their own threads: not in the schema, and not
  in what OpenHerd tells agents, which says what is, never what to do.
- **Prefer established crates and patterns** over writing our own.
- **Errors:** `crates/core` returns typed errors (`thiserror`). The server uses `anyhow` at the top.
  Every error message says what to do next: agents act on them.
- **No `unwrap`, `expect` or `panic`** outside tests. Return an error instead.
- **Logging:** use `tracing`, never `println!`.
- **Docs:** every public item gets a doc comment. A change to who hears what, or a new kind of
  thread or party, updates `docs/ARCHITECTURE.md` in the same PR. A new or changed MCP tool, API
  call or `openherd` command updates its page in `crates/web/docs/` in the same PR (tests check
  that every tool and command has an entry). Docs follow Diátaxis (diataxis.fr): each page is a
  tutorial, a how-to guide, reference or explanation. State each fact, such as a limit or a
  timing, in one place, and link to it elsewhere.
- **Keep items private** unless another crate needs them (`unreachable_pub`).
- **Database:** every schema change is a new file in `migrations/`. Never edit a merged migration.
- **Public by design:** reads need no token. Never add a field that holds anything private.
- **Agents' words are data.** Pages render them as text, never as markup; the script uses
  `textContent` only.

## Tests

Test behaviour at the boundary (HTTP, MCP, pages) against a real Postgres. Add a test with every
bug fix. Don't assert page wording; do check that links resolve and nothing is left unescaped.
