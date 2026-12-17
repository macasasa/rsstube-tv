'use strict';
// A held video on its way from the server to the interface's own player. The page
// asks for rsstube-media://server/<videoID>/video and never learns the server's
// address or this device's key: both are added here, and only a video's own files
// can be asked for.

const SCHEME = 'rsstube-media';
// What the page may ask for: nothing else on the server is reachable this way.
const FILE = /^\/([\w-]{11})\/(video|video-high|thumbnail)$/;
const CAPTIONS = /^\/media\/[\w-]{11}\/captions\/\d+$/;
const RETRIES = 2;

// Before the app is ready. `stream`: a video plays while it arrives.
function registerScheme(protocol) {
  protocol.registerSchemesAsPrivileged([{ scheme: SCHEME, privileges: { standard: true, secure: true, stream: true } }]);
}

// fetch(path, options): the server's answer to a request with this device's key.
// onLost(videoID): the server can't give this video any more. Chromium would play
// out what it has and keep asking for some twenty seconds before it says so.
function answerer({ fetch, onLost, wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)) }) {
  return async (request) => {
    const url = new URL(request.url);
    const [, videoID, file] = (url.host === 'server' && FILE.exec(url.pathname)) || [];
    if (!videoID || request.method !== 'GET') return new Response(null, { status: 404 });
    const range = request.headers.get('range');
    const lost = () => { if (file !== 'thumbnail') onLost(videoID); };
    for (let attempt = 0; ; attempt++) {
      try {
        const answer = await fetch(`/media/${videoID}/${file}`, { headers: range ? { Range: range } : {}, signal: request.signal });
        // 416: asked past the end, which is the player's business.
        if (!answer.ok && answer.status !== 416) lost();
        return answer;
      } catch {
        // The player went away, or asks for another part: nothing is wrong.
        if (request.signal && request.signal.aborted) return new Response(null, { status: 499 });
        // Wi-Fi hiccups; a server restarts.
        if (attempt >= RETRIES) { lost(); return new Response(null, { status: 502 }); }
        await wait(700);
      }
    }
  };
}

module.exports = { SCHEME, CAPTIONS, registerScheme, answerer };
