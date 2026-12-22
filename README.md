# Halflife

A self-hosted tracker that estimates how much of a substance is active in
the body from a log of doses, using a one-compartment pharmacokinetic model.
A Rust server does every calculation; a TypeScript PWA logs doses, including
offline.

Work in progress. See [`docs/design.md`](docs/design.md) for the design and
the build phases.

## Running the server

It needs Postgres and an OIDC provider. Configuration is environment
variables only:

| Variable | Required | Default |
| --- | --- | --- |
| `DATABASE_URL` | yes | |
| `PUBLIC_URL` | yes | |
| `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` | yes | |
| `LISTEN_ADDR` | | `0.0.0.0:8080` |
| `METRICS_ADDR` | | `0.0.0.0:9100` (keep this unpublished) |
| `SESSION_DAYS` | | `90` |
| `STATIC_DIR` | | `web` (`/app/web` in the image) |
| `RUST_LOG` | | `info` |

Register the client with the provider using the redirect URI
`$PUBLIC_URL/auth/callback`, the authorization-code flow, PKCE, and the
`openid profile` scopes. Migrations run automatically at startup.

```
cd server && cargo test
docker build -t halflife .
```

## Working on the frontend

```
cd web && npm install && npm run dev
```

Vite serves it on port 5173 and proxies `/api` and `/auth` to a server on
port 8080, so the browser sees the single origin it will in production.
`npm run check` type-checks; `npm run build` writes `web/dist`, which is
what `STATIC_DIR` points at.

The toolchain can live in a container instead of on the host: see
[`dev/README.md`](dev/README.md).

## Releasing

A release is a tag. Set the version in `server/Cargo.toml`, commit it,
then:

```
git tag v0.2.0 && git push origin v0.2.0
```

The release workflow runs the tests, refuses the tag if it disagrees with
the crate's version, builds the image and pushes it to this repository's
GHCR package as `ghcr.io/<owner>/halflife:0.2.0`. The run's summary prints
the `tag@digest` line to deploy; nothing is published as `latest`, because
what runs somewhere should be a thing someone chose.

If a tag doesn't set the workflow off — a tag pushed in the same breath
as a change to the workflow itself sometimes doesn't — run Release from
the Actions tab against that tag, or delete the tag and push it again.

The first release creates the package as private. Make it public once, in
the package's settings on GitHub, if the host is to pull it without
credentials.
