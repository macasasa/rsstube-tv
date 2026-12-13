# Languages

RSSTube speaks English, German, Spanish, French, Italian, Japanese and Portuguese: the
iPhone app's languages. The TV app, the page a phone opens for Add from Phone, and the
server's own pages in a browser all read the same tables.

## How it works

- **A table per language**, `lang/<code>.json`: `{"English phrase": "translation"}`. English
  is the key, so English needs no table and is what shows for anything a table lacks.
  Spanish is Spain's and Portuguese is Brazil's, as on the iPhone.
- **Every string goes through `t('English phrase', values)`**: `ui/js/base.js` for the TV,
  `server/src/server/pages/base.js` for the server's pages, `core/language.js` for what
  `main.js` asks before there is a window. `{name}` in a phrase is replaced from `values`.
- **A count goes through `plural(n, '{n} video', '{n} videos')`**. The first phrase is used
  where the language counts `n` as one (French counts none as one too), the second for
  every other number. Never write the digit into a phrase.
- **Sentences put side by side go through `sentences(a, b)`**: a space between them, and
  nothing in Japanese. A phrase is never built from pieces of a sentence: the word order
  differs by language.
- **One English word, two meanings**: the phrase ends in `|context` (`History|icon` is the
  past, `History` the list of played videos). The tables tell them apart and the context is
  never shown.
- **Which language**: the first one in the person's own list that RSSTube speaks, English
  when there is none (`core/language.js` `pick`).
  - The TV app reads the system's languages (`LANG`, `LANGUAGE`). `main.js` hands the table
    to the interface, which waits for it before drawing anything. The phone's page speaks
    the TV's language.
  - The server's pages read the browser's languages and fetch `/lang/<code>.json` from the
    server, which has the tables built in (`server/src/server/http.rs`).
- **Dates and numbers** are said in the same language (`Intl`).
- **Text from elsewhere** stays as it is: titles, channel names, and a starter channel's
  topic in a local group, which is already in its own people's language. The topics
  written in English (the worldwide, British and Indian channels) are in the tables.

## Adding or changing a phrase

Write it in English in the code, then add it to every table: `npm test`
(`test/language.test.js`) fails a phrase that any table is missing, a table entry nothing
says, different `{values}`, and an em dash anywhere. The iPhone app's
`Localizable.xcstrings` (in the iOS repository) is the reference: a thing both apps have
is called the same in both.

Translations are short (a television is read from a sofa), follow the language's own
capitalization, and keep RSSTube, YouTube, Shorts and the like as they are.

## Checking a language on the screen

```sh
scripts/check.sh language-check.js --debug-language=de   # add --debug-skip-onboarding to skip the first run
```

It walks the app's screens in that language, lists text that doesn't fit its place and
text that stayed English, and writes a picture of every screen to `$OUT` to look at.
`--debug-language=<code>` starts the app in a language whatever the system speaks; the
other checks run in English.

## Adding a language

A table in `lang/`, its code in `LANGUAGES` (`core/language.js` and
`server/src/server/pages/base.js`) and in the pages the server serves (`http.rs`). The
test fails until the three agree.
