RSSTube for Linux and the Steam Machine

Install
1. Plug this drive into the Steam Machine and switch to Desktop Mode
   (Steam button, Power, Switch to Desktop).
2. Open Konsole and run:   bash /run/media/deck/<drive name>/install.sh
   (or drag install.sh into the Konsole window after typing "bash ").
3. Return to Gaming Mode. RSSTube is in Library, Non-Steam.

On any other Linux, run the same install.sh in a terminal. It asks whether to add
RSSTube to Steam when Steam is installed, and on Ubuntu it asks for your password
once, for the built-in browser's sandbox.

Nothing else needs installing. Your library lives in
~/.config/RSSTube and is kept. Later versions come to the app itself: a line in its
side menu says when one is out, and Update installs it.
If RSSTube has no cover picture in the Steam library, restart Steam and run
install.sh once more.

Controls
  A        select / play           B        back
  X        mark watched            Y        a video's options
  LB / RB  previous / next video   LT / RT  back / forward 10 seconds (hold or tap
  Start    play / pause                     quickly for bigger jumps)
  Steam + X opens the on-screen keyboard for typing a link or a search.

Adding with a phone: choose Add from Phone and scan the code with a phone on the
same Wi-Fi. Paste YouTube links there, or send a channel file.

Bringing your channels from the iPhone app: there, Settings, Import & Export,
Export as OPML, Save to Files; then Add from Phone here and choose that file. Or
put the file on a USB drive or in Downloads; here, Settings, Import & Export,
Import Channels (OPML).

One library for every device at home: run the RSSTube server on a home server,
then here Settings, Library Storage, RSSTube Server. It shows a code that
you approve on the server's page.
