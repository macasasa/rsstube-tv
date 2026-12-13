'use strict';
// The translations: every phrase the app and the server's pages can say is in every
// language's table, with the same {values}, and no table carries a phrase nothing
// says or an em dash.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');

const language = require('../core/language');
const phone = require('../core/phone');

const root = path.join(__dirname, '..');
const read = (file) => fs.readFileSync(path.join(root, file), 'utf8');
const inFolder = (folder) => fs.readdirSync(path.join(root, folder)).filter((name) => name.endsWith('.js')).map((name) => `${folder}/${name}`);
// Where text is said: the TV's interface, the server's own pages, and main.js before there is a window.
const SOURCES = ['main.js', ...inFolder('ui/js'), ...inFolder('server/src/server/pages')];

// t() and plural() given something other than the phrase itself. Each of these is
// text that comes from elsewhere, gathered below by name, or the helpers' own insides.
const NOT_A_PHRASE = [
  'text, values', 'text', 'counts.select(n) === \'one\' ? one : many, { n, ...values }',
  'channel.topic',                           // a starter channel's topic
  'group.title',                             // a group of folder icons
  '(name === \'tv\' ? \'TV\' : name.charAt(0).toUpperCase() + name.slice(1)) + \'|icon\'',   // a folder icon's name
  'phonePage.STRINGS[key]'                   // the phone's page
];

// The arguments of the call whose "(" is at `open`, split at its own commas.
function argumentsAt(text, open) {
  const found = [];
  let depth = 0, start = open + 1, quote = null;
  for (let i = open; i < text.length; i++) {
    const character = text[i];
    if (quote) {
      if (character === '\\') i++;
      else if (character === quote) quote = null;
      continue;
    }
    if ('\'"`'.includes(character)) quote = character;
    else if ('([{'.includes(character)) depth++;
    else if (')]}'.includes(character)) {
      depth--;
      if (depth === 0) { found.push(text.slice(start, i).trim()); return found; }
    } else if (character === ',' && depth === 1) { found.push(text.slice(start, i).trim()); start = i + 1; }
  }
  throw new Error('a call that never closes');
}

// 'It\'s' as written in the source → It's. Null for anything but one plain string.
function literal(source) {
  const quote = source[0];
  if (!'\'"`'.includes(quote) || source[source.length - 1] !== quote) return null;
  let out = '';
  for (let i = 1; i < source.length - 1; i++) {
    if (source[i] === quote) return null;      // two strings joined
    if (source[i] === '\\') { i++; out += source[i] === 'n' ? '\n' : source[i]; } else out += source[i];
  }
  return quote === '`' && out.includes('${') ? null : out;
}

// Every phrase in the sources, and every call the test can't read.
function gather() {
  const phrases = new Map();
  const unreadable = [];
  const add = (phrase, where) => { if (!phrases.has(phrase)) phrases.set(phrase, where); };
  for (const file of SOURCES) {
    const text = read(file);
    for (const match of text.matchAll(/(?<![\w.$])(t|plural)\(/g)) {
      const line = text.slice(0, match.index).split('\n').length;
      const lineText = text.split('\n')[line - 1];
      if (lineText.trim().startsWith('//') || lineText.trim().startsWith('*')) continue;
      const where = `${file}:${line}`;
      const given = argumentsAt(text, match.index + match[0].length - 1);
      const whole = text.slice(match.index + match[0].length, text.indexOf('\n', match.index)).replace(/\)[^)]*$/, '');
      if (NOT_A_PHRASE.some((known) => given.join(', ') === known || whole.startsWith(known))) continue;
      const said = match[1] === 't' ? [given[0]] : [given[1], given[2]];
      for (const source of said) {
        const phrase = source ? literal(source) : null;
        if (phrase === null) unreadable.push(`${where}: ${match[1]}(${given.join(', ').slice(0, 80)})`); else add(phrase, where);
      }
    }
  }
  // The phone's page, whose text main.js translates (the placeholder is an address, not words).
  for (const [key, phrase] of Object.entries(phone.STRINGS)) if (key !== 'placeholder') add(phrase, 'core/phone.js');
  // Folder icons: the server names them and their groups; a label is the name, capitalized.
  const icons = read('server/src/core/folder_icons.rs').split('#[cfg(test)]')[0];
  for (const match of icons.matchAll(/\("([A-Z][^"]*)", &\[/g)) add(match[1], 'folder_icons.rs');
  for (const match of icons.matchAll(/\("([a-z]+)", "M/g)) add((match[1] === 'tv' ? 'TV' : match[1][0].toUpperCase() + match[1].slice(1)) + '|icon', 'folder_icons.rs');
  // Starter channels: the topics written in English are said in the app's language.
  // A local group's topic is already in its own people's language.
  const starters = JSON.parse(read('server/src/core/starter-channels.json'));
  for (const channel of starters.channels) if (['global', 'gb', 'in'].includes(channel.group)) add(channel.topic, 'starter-channels.json');
  return { phrases, unreadable };
}

const values = (phrase) => [...new Set(phrase.match(/\{\w+\}/g) || [])].sort().join(' ');

test('the app\'s language is the first of the system\'s that RSSTube speaks', () => {
  assert.equal(language.pick(['de-AT', 'en-US']), 'de');
  assert.equal(language.pick(['fi-FI', 'pt_BR.UTF-8', 'en']), 'pt');
  assert.equal(language.pick(['en-GB', 'de']), 'en', 'English first is English, not the next one with a table');
  assert.equal(language.pick(['ja']), 'ja');
  assert.equal(language.pick(['fi', 'C']), 'en');
  assert.equal(language.pick([]), 'en');
  assert.equal(language.pick(null), 'en');
  assert.deepEqual(language.strings('en'), {});
  assert.deepEqual(language.strings('../package'), {}, 'only a language\'s own table is ever read');
});

test('a phrase is filled in, and its context is never shown', () => {
  const t = language.speaker({ 'History|icon': 'Geschichte', '{n} videos in {where}.': '{n} Videos in {where}.' });
  assert.equal(t('History|icon'), 'Geschichte');
  assert.equal(t('{n} videos in {where}.', { n: 3, where: 'Musik' }), '3 Videos in Musik.');
  const english = language.speaker({});
  assert.equal(english('History|icon'), 'History');
  assert.equal(english('{address} isn\'t answering.', { address: 'nas.local' }), 'nas.local isn\'t answering.');
});

test('every phrase can be read by this test', () => {
  const { phrases, unreadable } = gather();
  assert.deepEqual(unreadable, [], 't() and plural() take the phrase itself, so a table can\'t miss it');
  assert.ok(phrases.size > 600, `only ${phrases.size} phrases found`);
  for (const phrase of phrases.keys()) assert.ok(!phrase.includes('—'), `an em dash in “${phrase}”`);
});

test('the tables are the languages the app, the pages and the server all name', () => {
  const tables = fs.readdirSync(path.join(root, 'lang')).filter((name) => name.endsWith('.json')).map((name) => name.slice(0, -5)).sort();
  assert.deepEqual(tables, [...language.LANGUAGES].sort());
  const pages = read('server/src/server/pages/base.js').match(/const LANGUAGES = \[([^\]]*)\]/)[1].match(/[a-z]+/g);
  assert.deepEqual(pages.sort(), tables, 'the server\'s pages');
  const served = [...read('server/src/server/http.rs').matchAll(/\("\/lang\/([a-z]+)\.json"/g)].map((match) => match[1]).sort();
  assert.deepEqual(served, tables, 'what the server serves');
});

for (const code of language.LANGUAGES) {
  test(`${code}: every phrase, with its values, and nothing else`, () => {
    const table = JSON.parse(read(`lang/${code}.json`));
    const { phrases } = gather();
    const missing = [...phrases.keys()].filter((phrase) => !(phrase in table));
    assert.deepEqual(missing, [], `missing from lang/${code}.json`);
    assert.deepEqual(Object.keys(table).filter((phrase) => !phrases.has(phrase)), [], `in lang/${code}.json, said nowhere`);
    for (const [phrase, said] of Object.entries(table)) {
      assert.ok(typeof said === 'string' && said.trim() === said && said, `“${phrase}” is empty or padded`);
      assert.ok(!said.includes('—'), `an em dash in “${said}”`);
      assert.ok(!/\|\w+$/.test(said), `a context left in “${said}”`);
      assert.equal(values(said), values(phrase), `the values of “${phrase}”`);
    }
  });
}
