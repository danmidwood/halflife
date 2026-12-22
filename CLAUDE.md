# Halflife

A self-hosted dose tracker: a Rust server that owns all calculation, and a
TypeScript (Svelte) PWA client. `docs/design.md` is the source of truth for
what has been agreed. Read it before changing behaviour, and update it in the
same change when a decision moves.

## Rules

- **No calculation in the client.** Everything that involves the
  pharmacokinetic model, or that aggregates doses, lives in the server. The
  client may format values (relative times, units) and manage its own queue
  of unsent writes. Nothing more. If a feature seems to need maths in
  TypeScript, add it to an API response instead.
- **No personal data in git, ever.** The repository is public. Real dose
  logs, NicTak exports, and anything derived from them (fixtures, snapshots,
  parity-check output) stay out of it. Test data is synthetic. Domains,
  email addresses and other identifying details don't belong in code, docs
  or commit messages either: configuration comes from environment
  variables.
- **Generic first.** Nothing in code or schema assumes a particular
  substance, route or drug class. Things that vary are configuration, e.g.
  a substance's elimination model, not a branch in code.
- **Ids are UUIDs.** Names are labels. Never look anything up by name.
- **Archive, don't delete,** for catalog entries (substances, products,
  variants), so logged doses always resolve. Doses themselves can be
  deleted.
- **Offline logging must never be blocked,** including by an expired
  session. A sign-in prompt can be shown, but never in the way of logging.
- **Ask before creating or pushing to anything on GitHub.**
- **The app exposes metrics, never alerts.** Alerting rules and delivery
  belong to the host's Prometheus and Alertmanager. Metrics carry no user
  data.

## Layout

- `server/`: Rust (axum, sqlx, tokio). The model is a pure module with no
  database access, and must stay that way so it can be tested in
  isolation.
- `web/`: Svelte, Vite, vite-plugin-pwa.
- `Dockerfile`: one image serving the API and the built frontend.
- `dev/`: the development container (toolchain, Node, Postgres, Claude
  Code). It has no Docker socket and no SSH keys, so commit inside it and
  push from the host. See `dev/README.md`.
