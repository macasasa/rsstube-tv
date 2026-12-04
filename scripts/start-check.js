'use strict';
// That the app starts: its window is up, its page drawn, its server answers. Run
// with --debug-run by scripts/check-linux.sh, against an installed copy, on each
// kind of Linux. A browser that can't start its sandbox never gets this far.
module.exports = async ({ app, window, library }) => {
  try {
    const drawn = await window.webContents.executeJavaScript('document.readyState === "complete" && document.body.children.length > 0');
    const channels = await library.channels();
    if (!drawn || !Array.isArray(channels)) throw new Error(`drawn: ${drawn}, channels: ${JSON.stringify(channels)}`);
    console.log(`RSSTube started: Electron ${process.versions.electron}, sandboxed: ${app.commandLine.hasSwitch('no-sandbox') ? 'no' : 'yes'}, ${channels.length} channels.`);
    app.exit(0);
  } catch (error) {
    console.log(`RSSTube did not start properly: ${error.message}`);
    app.exit(1);
  }
};
