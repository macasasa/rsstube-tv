'use strict';
// A caption as one line of plain text. The lyrics code needs it to compare a
// lyrics line with what the video's captions say; everything else about captions
// (and every other rule) is the server's.

const NOTES = /^[♪♫♬♩\s]+|[♪♫♬♩\s]+$/g;

// One line of plain text: captions break lines for the video's width, and lyrics
// come wrapped in music notes.
function cleanCaption(raw) {
  const text = String(raw).replace(/​/g, '').split(/\s+/).filter(Boolean).join(' ');
  const stripped = text.replace(NOTES, '');
  if (!stripped || !stripped.replace(/[[\]()♪♫♬♩\s]/g, '')) return text ? '♪' : '';
  return stripped;
}

module.exports = { clean: cleanCaption };
