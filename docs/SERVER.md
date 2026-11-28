# The RSSTube server

One program (`server/`, Rust) that holds every user's library and is the only thing that talks
to YouTube. Apps and browsers talk to it over HTTP with JSON. This page is the contract: what an
app may ask and what it gets back.

## Running it

```sh
rsstube-server --data <folder> --listen <address:port> [--trust-proxy]
```

- Everything is kept in `<folder>/rsstube.db` (SQLite). A snapshot of the folder is a backup.
- The same from the environment: `RSSTUBE_DATA`, `RSSTUBE_LISTEN`, `RSSTUBE_TRUST_PROXY=1`.
- It speaks plain HTTP. Reach it from outside the home network through a VPN, a tunnel or a
  reverse proxy that adds HTTPS; never forward a port to it.
- `--trust-proxy` only when a proxy is the only way in: its `X-Forwarded-For` (last entry) and
  `X-Forwarded-Proto` are then believed, for counting wrong sign-ins per visitor and marking the
  cookie `Secure`.
- Stopped with Ctrl-C or SIGTERM, it finishes what it is doing and writes what isn't written.

On TrueNAS: [TRUENAS.md](TRUENAS.md).

Opened in a browser, the server shows its own pages (built into the program): setting it up,
signing in, letting a device in by its code, devices, the library as a file in and out, and for
the admin, users. Watching happens in the app.

## Who is asking

- **The first user is the admin**, made on the setup page while there is no user. Admins make
  the others. The last admin can't be demoted, disabled or deleted.
- **An app** sends `Authorization: Bearer <key>`.
- **A browser** signs in with `"cookie": true` and gets the key in a cookie (`HttpOnly`,
  `SameSite=Strict`). Every request of its that changes something must carry the header
  `X-RSSTube-Request: 1`, and its `Origin`, when sent, must be the server.
- **A TV or app is linked, not signed in:** it asks for a code, shows it, and collects its key
  once someone signed in has approved the code. That key lasts until revoked.
- A browser's key ends after 30 days unused. A new password signs the user's other browsers out.
- Wrong passwords, wrong link codes and wrong kid PINs make the asker wait, longer each time.

## Answers

Always JSON. A refusal the person should read comes with status 200 as `{"error": "<word>"}`
(`empty`, `taken`, `weak`, `wrong`, `lastAdmin`, `notFound`, `expired`, `tooMany`, …).
Other statuses: 400 `bad` (wrong arguments), 401 `signIn`, 403 `notAllowed`, 404 `notFound`,
413 `tooBig`, 429 `wait` with `seconds`, 500 `broken`, 503 `busy`.

## Open to anyone

| Request | Body | Answer |
| --- | --- | --- |
| `GET /api/status` | | `{name, version, needsSetup}` |
| `POST /api/setup` | `{name, password, device, cookie?}` | as sign-in; works once |
| `POST /api/sign-in` | `{name, password, device, cookie?}` | `{key, user}`, or `{user}` and a cookie |
| `POST /api/link/start` | `{device}` | `{code, secret, expiresIn}` |
| `POST /api/link/collect` | `{secret}` | `{waiting: true}`, then once `{key, user}` |

## Signed in

| Request | Body | Answer |
| --- | --- | --- |
| `GET /api/me` | | `{user, devices}` |
| `POST /api/me/password` | `{current, new}` | `{}` |
| `POST /api/sign-out` | | `{}` |
| `POST /api/devices/rename`, `/remove` | `{id, name?}` | `{}` |
| `POST /api/link/waiting` | `{code}` | `{device}`: what is about to be let in |
| `POST /api/link/approve` | `{code}` | `{}` |
| `GET /api/events?after=<cursor>` | | `{cursor, notices}`; held open up to 25 s |
| `POST /api/library/<call>` | a list of arguments | `{result}` |
| `POST /api/rules/<call>` | a list of arguments | `{result}` |

`/api/events` without `after`, or with a cursor the server no longer has (it restarted), answers
`{cursor, reset: true}`: redraw everything and carry on from that cursor. A notice is
`{name: "changed", detail: "videos" | "channels" | "playlists" | "profiles" | "settings" | "filter" | "progress" | "refresh"}`
or `{name: "refresh", detail: {done, total}}`.

**Library calls** are the ones the interface has always made, with the same arguments and
answers (`server/src/server/calls.rs` is the list): `state`, `sidebar`, `list`, `channels`,
`subscribe`, `refresh`, `setWatched`, `saveProgress`, `createPlaylist`, `lookup`, `queue` and
the rest, plus `importOPML`, `exportOPML`, `importBackup`, `exportBackup`, which take and give
the file's text. Each user has one library; each device has its own place in it (the open
profile, each list's filter, the picture quality).

**Rule calls**: `resumePosition`, `skipTap`, `timestamps`, `mathQuestion`, `parseCaptions`,
`bestTrack`.

## Admin

`GET /api/admin/users`, and `POST /api/admin/users/create` `{name, password, isAdmin?}`,
`/rename` `{id, name}`, `/password` `{id, password}`, `/admin` `{id, isAdmin}`, `/disabled`
`{id, isDisabled}`, `/delete` `{id}`, `/devices` `{id}`, `/devices/remove` `{userID, id}`.
Deleting a user deletes their library and devices.
