# RSSTube server on TrueNAS

One dataset, one YAML. The server then holds the library for every device in the house, can keep
the videos you choose, and a
snapshot of the dataset is its backup. The recipe is [deploy/truenas.yaml](../deploy/truenas.yaml).
It names the server's image, `ghcr.io/macasasa/rsstube-server`, which holds the server program
and nothing else ([deploy/Dockerfile](../deploy/Dockerfile)), and the downloader's
([deploy/Dockerfile.worker](../deploy/Dockerfile.worker)). All of it is run for real, with Docker,
on every pull request (`scripts/check-truenas.sh`, `scripts/check-worker.sh`). The menu names below are TrueNAS's (the
Linux-based one, with Apps) and may differ a little by version.

## Install

1. **A dataset.** Datasets, Add Dataset, name it `rsstube`, preset **Apps** (so it belongs to
   the `apps` user, number 568, which the server runs as).
2. **The app.** Apps, Discover Apps, the three dots, **Install via YAML**. Name it `rsstube`,
   paste `deploy/truenas.yaml`, and change the one line under `volumes` to the dataset's path
   (`/mnt/<pool>/rsstube:/data`). TrueNAS fetches the image and starts it.
3. **The first user.** Open `http://<the NAS's address>:8787` in a browser on the home network
   and make the first user. That one is the admin.

## Connect a device

In the app: Settings, Library Storage, RSSTube Server. Type the same address and the name and
password you use on the server's page. Or choose Use a Code Instead: the app shows a code, and on
the server's page, signed in, you type that code (or scan the picture with a phone) and let the
device in. If the device already has a library and the server's is empty, it offers to bring it
along.

A device that signed in is asked for the password again after 30 days without use, and when the
password changes. One let in by a code stays until it is removed.

A device is removed again on the server's page, under Devices; it stops working at once.

## Download to Server

The YAML has a second service, `downloader`: it fetches the videos people choose, so they play
from the NAS, without YouTube. It does nothing until you turn it on.

1. On the server's page, signed in as the admin: Settings, Server Downloads, switch **Downloads**
   on and type how many gigabytes videos may take.
2. “Downloader” appears there within a minute, with a code. Its log (Apps, rsstube, the
   downloader's logs) shows the same code. Choose **Allow**.
3. Open a video's or a playlist's menu, on the TV or in a browser: Download to Server. Server
   Downloads, in the side menu, shows how far it is.

- **Who may download** is a button on each user, in Settings, Users. Admins may from the start.
- **An update for the downloader** comes whenever yt-dlp has a new build, often several times a
  week: YouTube changes, and an old downloader stops working. “Waiting for a downloader update”
  on the Server Downloads page means exactly that: run TrueNAS's Update.
- **YouTube turns a home away** that asks for too much. Downloads go one at a time with pauses,
  and stop when YouTube says so: for 15 minutes, then longer each time it still says no. They
  go on by themselves. A VPN makes that likelier: its address is shared with strangers, and
  YouTube judges them together. Let the NAS download through the home's own connection.
- **Without it:** delete the `downloader` service and the `volumes:` block at the end.
- **Coming from a YAML without it:** Apps, rsstube, Edit, and paste today's
  [deploy/truenas.yaml](../deploy/truenas.yaml) with your dataset's path.

## Look after it

- **Update:** TrueNAS's own Update, as for any app. Each published release moves the image's
  `latest`; TrueNAS looks about once a day (Apps, Configuration, Settings, "Check for docker
  image updates", on as it comes), shows the update on rsstube, and Update or Update All fetches
  it and restarts the app. The library file is upgraded by the new program when it needs to be,
  and an older program can't open it after that, so the snapshot from before is the way back.
- **Hearing of a new version:** the server's page tells an admin too: a line, Update Available,
  in the side menu, with what is new. It only says so; updating stays TrueNAS's. Settings,
  About has the switch that stops the server asking GitHub for the newest version.
- **Stay on a version:** in the YAML (Apps, rsstube, Edit), name a version instead of `latest`:
  `ghcr.io/macasasa/rsstube-server:0.3.0`. Pair updates with a periodic snapshot task on the
  dataset.
- **Back up:** a snapshot of the dataset. The library is `library/rsstube.db` in it,
  the videos are in `media/`: a dataset of their own keeps the library's snapshots small.
- **Videos of your own:** the server keeps video files in `media/` in the dataset. Put an MP4
  named with its `[videoID]` in `media/import` and everyone who has that video plays the file;
  Settings on the server's page lists them, and says why a file wasn't taken. To keep them on
  another disk, give them a dataset of their own (preset Apps) and add a second line under
  `volumes`: `/mnt/<pool>/rsstube-media:/data/media`.
- **Users:** the admin makes them on the server's page. Each has their own library and devices.

## Coming from the earlier YAML

Until version 0.3.0 the YAML ran a plain Alpine image and downloaded the server program at each
start, which TrueNAS's Update never saw. To move: Apps, rsstube, Edit, replace the whole YAML
with today's [deploy/truenas.yaml](../deploy/truenas.yaml), and put your dataset's path back in
the line under `volumes`. The library stays where it is. The file `rsstube-server-linux-x64` in
the dataset is no longer used and can be deleted.

## From outside the home network

Never forward a port to it. Reach it through a VPN (Tailscale, WireGuard) or a tunnel that adds
HTTPS. Behind a tunnel or a reverse proxy that is the only way in, add `environment:` with
`RSSTUBE_TRUST_PROXY: "1"` to the service in the YAML, so wrong sign-ins are counted per visitor
and the browser's cookie is marked for HTTPS only ([SERVER.md](SERVER.md)).
