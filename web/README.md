# GUI of 3lisx

React and TypeScript, no other libraries in the browser. Why, is recorded in
[ADR-0019](../docs/DECISIONS.md#adr-0019-how-the-gui-is-built-and-delivered).

| Place | Content |
| --- | --- |
| `src/api.ts` | All requests to the [API](../docs/API.md) |
| `src/texts.ts` | All texts, in English and German |
| `src/pages/` | One file per page |
| `src/sites/` | The form for a site and what it becomes in the configuration |
| `src/second-factor/` | Setting up and removing the second factor |
| `tests/` | Browser tests against the real executable |

`npm run build` creates the files in `dist/`. The next `cargo build` takes them into the
executable. `npm run format` formats the code. The other commands are in
[TESTING.md](../docs/TESTING.md#run-the-checks-locally).
