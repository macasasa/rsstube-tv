# Security

RSSTube's server holds people's libraries and lets devices in, so problems in it matter.

## Reporting a problem

Write to **niko@myhappy.work** with what you found and how to see it. Please don't open a
public issue for something that could be used against people running a server before there
is a fix. You'll get an answer, and credit in the fix's notes if you want it.

## What the server is built to resist

- **Someone on the network who isn't a user:** nothing but the setup page (while there is no
  user), signing in, and asking for a link code is open. Wrong passwords, wrong codes and
  wrong kid PINs make the asker wait, longer each time.
- **Another website open in a signed-in browser:** the sign-in cookie can't be read by
  scripts and isn't sent from other sites, and anything that changes something needs a
  header only the server's own pages can set.
- **A stolen copy of its file:** passwords are Argon2id hashes, and device keys are stored
  only as hashes.
- **Being used to reach the home network:** it requests YouTube's own addresses and nothing
  else, whatever it is asked. Only the downloader, where there is one, fetches videos: it
  is given a video's ID, never an address.
- **Reaching files it shouldn't:** only files the server wrote down itself are served, by a
  video's ID and never by a path, and only to a user who has that video.
- **A worker gone bad:** the downloader is a program of its own, let in by an admin. Its key
  can ask for work, send the files of the job it was given and nothing else: no library, no
  user, no setting, no deleting. What it sends is checked before it is kept, and never more
  than there is room for.

## What it isn't built for

Being reachable from the internet directly. It speaks plain HTTP: put it behind a VPN or a
tunnel that adds HTTPS ([docs/TRUENAS.md](docs/TRUENAS.md)). And it trusts its users: a
signed-in user can do anything to their own library, and an admin anything to anyone's.
