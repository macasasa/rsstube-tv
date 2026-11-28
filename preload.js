'use strict';
// The only door between the interface and the rest of the app: library calls, a few
// app calls, the library's change notices and what a phone sent. The page itself has no Node access.

const { contextBridge, ipcRenderer } = require('electron');

const debug = {};
for (const value of process.argv) {
  const match = /^--debug-([a-z-]+)(?:=(.*))?$/.exec(value);
  if (match) debug[match[1]] = match[2] ?? true;
}

contextBridge.exposeInMainWorld('host', {
  library: (method, ...values) => ipcRenderer.invoke('library', method, ...values),
  app: (method, ...values) => ipcRenderer.invoke('app', method, ...values),
  onLibrary: (listener) => ipcRenderer.on('library', (event, name, detail) => listener(name, detail)),
  onPhone: (listener) => ipcRenderer.on('phone', (event, message) => listener(message)),
  onServer: (listener) => ipcRenderer.on('server', (event, what) => listener(what)),
  debug
});
