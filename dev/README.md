# Development container

Everything needed to work on Halflife (the Rust toolchain, Node, Postgres 18
and Claude Code) in one image, so the host needs none of it. It is not the
release image; that is the `Dockerfile` at the repository root.

```
docker build --build-arg UID=$(id -u) -t halflife-dev dev
```

`UID` should be the host user's, so files written to the bind-mounted
checkout aren't owned by root.

## Running it

How the container is created is left to whoever hosts it, because the paths
and names are theirs. What it needs:

- **The checkout** bind-mounted at `/work`.
- **A volume at `/home/dev`.** It holds cargo's cache, build output
  (`CARGO_TARGET_DIR` points inside it, so `target/` stays out of the
  checkout), the local Postgres data, and Claude's login and memory.
- **A git identity,** as `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`,
  `GIT_COMMITTER_NAME` and `GIT_COMMITTER_EMAIL`, for commits made inside.

And what it should not get:

- **No Docker socket.** Access to it is root on the host, which would defeat
  the point of a container. The release image is therefore built outside:
  by CI, or by hand on the host.
- **No SSH keys.** Commit inside, push from the host.
- **No published ports.** The local Postgres trusts every connection on
  127.0.0.1 and the app's metrics listener is meant to stay private.

## Inside

`halflife-pg start` initialises a throwaway Postgres on first use, starts it,
and prints a `DATABASE_URL` for it. `stop` stops it and `reset` deletes its
data. Then, for example:

```
export DATABASE_URL=$(halflife-pg start)
cd server && cargo test
```

Run `claude` and sign in once; the login lives in the volume.

## Looking at the frontend

There is no browser on the host side of this setup, so the container has a
headless Chromium and screenshots itself.

```
cd web && npm install && npm run build
halflife-demo start          # throwaway database, synthetic doses, a session
npm run shoot -- --url <url> --cookie <cookie> --out /tmp/shots
halflife-demo stop
```

`halflife-demo start` prints the url and cookie to pass. Its data is
invented and its database is thrown away; screenshots of real doses are
personal data, so keep them out of the repository.

For live reloading instead, `npm run dev` serves on port 5173 and proxies
`/api` and `/auth` to a server on 8080.
