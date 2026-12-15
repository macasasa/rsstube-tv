'use strict';
// Which graphics card unpacks video, on a machine with more than one (a card, and the
// small one inside the processor). On X11, which is what Steam's Game Mode gives an
// app, Chromium can draw on one and unpack on the other; the picture can't be handed
// over, its graphics process crashes and the video stops. So the card is named for it.

// cards: [{node: 'renderD128', connected: a screen is plugged into it, boot: the
// machine started its screen on it}]. The one that draws the screen, as far as Linux
// tells: where the screen is, then where the machine started. Null: nothing to choose,
// or nothing to choose by, and Chromium decides as it always did.
function cardForVideo(cards) {
  const usable = cards.filter((card) => card.node);
  if (usable.length < 2) return null;
  const connected = usable.filter((card) => card.connected);
  const candidates = connected.length ? connected : usable;
  if (candidates.length === 1) return candidates[0].node;
  const boot = candidates.find((card) => card.boot);
  return boot ? boot.node : null;
}

module.exports = { cardForVideo };
