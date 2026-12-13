'use strict';
// Which language RSSTube speaks, and its text: a table per language in lang/, English
// as the key, so English itself needs none. The TV app and the server's own pages
// read the same tables. A test fails a phrase that any table is missing.

const fs = require('fs');
const path = require('path');

// The iPhone app's languages. Portuguese is Brazil's, Spanish is Spain's, as there.
const LANGUAGES = ['de', 'es', 'fr', 'it', 'ja', 'pt'];

// The first language the person reads that RSSTube speaks, from the system's list in
// their order ("de-AT", "pt_BR.UTF-8"). English when there is none.
function pick(preferred) {
  for (const tag of preferred || []) {
    const code = String(tag).toLowerCase().split(/[-_.@]/)[0];
    if (code === 'en' || LANGUAGES.includes(code)) return code;
  }
  return 'en';
}

// A language's table. Empty for English, and for a table that can't be read: the
// app then speaks English instead of not starting.
function strings(language, folder = path.join(__dirname, '..', 'lang')) {
  if (!LANGUAGES.includes(language)) return {};
  try { return JSON.parse(fs.readFileSync(path.join(folder, `${language}.json`), 'utf8')); } catch { return {}; }
}

// {name} in a phrase is replaced from `values`.
const fill = (template, values) => (values ? template.replace(/\{(\w+)\}/g, (whole, key) => (key in values ? values[key] : whole)) : template);

// Where one English word means two things ("History" the list, and the past), a
// phrase ends in "|context": the tables tell them apart, and it is never shown.
const withoutContext = (text) => text.replace(/\|\w+$/, '');

// t() for where there is no interface: the questions asked before the window opens.
function speaker(table) {
  return (text, values) => fill(table[text] || withoutContext(text), values);
}

module.exports = { LANGUAGES, pick, strings, fill, withoutContext, speaker };
