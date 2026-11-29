# RSSTube server on TrueNAS

One dataset, one YAML. The server then holds the library for every device in the house, and a
snapshot of the dataset is its backup. The recipe is [deploy/truenas.yaml](../deploy/truenas.yaml);
it is run for real, with Docker, on every pull request (`scripts/check-truenas.sh`). The menu
names below are TrueNAS's (the Linux-based one, with Apps) and may differ a little by version.

## Install

1. **A dataset.** Datasets, Add Dataset, name it `rsstube`, preset **Apps** (so it belongs to
   the `apps` user, number 568, which the server runs as).
2. **The app.** Apps, Discover Apps, the three dots, **Install via YAML**. Name it `rsstube`,
   paste `deploy/truenas.yaml`, and change the one line under `volumes` to the dataset's path
   (`/mnt/<pool>/rsstube:/data`). On its first start the app fetches the server program from
   the newest published release on GitHub and keeps a copy in the dataset.
3. **The first user.** Open `http://<the NAS's address>:8787` in a browser on the home network
   and make the first user. That one is the admin.

## Connect a device

In the app: Settings, RSSTube Server, Connect to a Server, and type the same address. It shows a
code. On the server's page, signed in, type that code (or scan the picture with a phone) and let
the device in. If the device already has a library and the server's is empty, it offers to bring
it along.

A device is removed again on the server's page, under Devices; it stops working at once.

## Look after it

- **Update:** restart the app (Apps, rsstube, Restart). Every start fetches the newest
  published release, checks it against the release's `SHA256SUMS`, and runs it; the library file
  is upgraded by the new program when it needs to be, and an older program can't open it after
  that, so the snapshot from before is the way back. TrueNAS's own Update button doesn't do this:
  it updates only the Alpine image the program runs in.
- **Stay on a version:** set `RSSTUBE_RELEASE` in the YAML (Apps, rsstube, Edit) to a release's
  tag, such as `v0.2.0`, instead of `latest`. `dataset` runs only the program in the dataset,
  never fetching. Without internet, or if GitHub can't be reached, the copy in the dataset runs.
- **Update by itself:** a cron job (System, Advanced, Cron Jobs, as root) running
  `docker restart rsstube` at night restarts it into the newest release. Pair it with a periodic
  snapshot task on the dataset.
- **Back up:** a snapshot of the dataset. The library is `library/rsstube.db` in it.
- **Users:** the admin makes them on the server's page. Each has their own library and devices.

## From outside the home network

Never forward a port to it. Reach it through a VPN (Tailscale, WireGuard) or a tunnel that adds
HTTPS. Behind a tunnel or a reverse proxy that is the only way in, add `--trust-proxy` to the
command in the YAML, so wrong sign-ins are counted per visitor and the browser's cookie is marked
for HTTPS only ([SERVER.md](SERVER.md)).
