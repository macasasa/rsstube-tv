'use strict';
// Says what the library holds and quits: for checking that a library is still there
// after a restart, and that one from before the server was carried over.
//   npx electron . --windowed --user-data=<folder> --debug-skip-onboarding --debug-run=scripts/library-check.js
module.exports = async ({ app, library }) => {
  try {
    const state = await library.state();
    console.log('profiles'.padEnd(20), JSON.stringify(state.profiles.map((profile) => profile.name || '(main)')));
    console.log('channels'.padEnd(20), JSON.stringify((await library.channels()).map((channel) => `${channel.title} [${channel.folder || ''}]`)));
    console.log('playlists'.padEnd(20), JSON.stringify((await library.sidebar()).playlists.map((playlist) => `${playlist.name} (${playlist.count})`)));
    console.log('filter'.padEnd(20), JSON.stringify(state.filter.show));
    if (process.env.MARK) { await library.setWatched([process.env.MARK], true); console.log('marked watched'.padEnd(20), process.env.MARK); }
    console.log('unwatched'.padEnd(20), (await library.sidebar()).counts.unwatched);
  } catch (error) {
    console.log('CHECK FAILED', error.stack);
  }
  app.quit();
};
