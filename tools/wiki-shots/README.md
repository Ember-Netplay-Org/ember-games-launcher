# Wiki screenshots

`npm --prefix tools/wiki-shots ci` once, then `npm --prefix tools/wiki-shots run shots` (or `... run shots -- <id>`) writes `docs/wiki/images/<id>.png`.
It serves `app/ui` with a fake backend (`mock.js`) and made-up data per screen (`scenes.js`); any page error fails the run.
Uses Playwright's Chromium (`npx playwright install chromium` if missing).
