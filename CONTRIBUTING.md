# Contributing

Thank you for your interest in 3lisx. The project is at an early stage, so please
open an issue before you start on anything larger than a fix. The
[roadmap](docs/ROADMAP.md) shows the next task.

Report vulnerabilities privately, as described in
[SECURITY.md](docs/SECURITY.md#reporting-a-vulnerability).

## Pull requests

- Keep them small, with one topic each.
- Add tests for new behaviour and for every fixed bug.
- Run the checks listed in [TESTING.md](docs/TESTING.md#run-the-checks-locally).
- Describe the change as explained in
  [TESTING.md](docs/TESTING.md#description-of-larger-changes).
- Record decisions that are hard to reverse in [DECISIONS.md](docs/DECISIONS.md).
- Say so if a substantial part was written by an AI system. You are responsible
  for everything you submit.

## Ground rules

- No own cryptography, no `unsafe` code, no insecure defaults.
- No unfinished feature presented as working.
- No keys, passwords or real customer configurations, not even in tests.
- New dependencies need a reason and a licence allowed in `deny.toml`, also in `web/`.

## Licence

Contributions are accepted under the [Apache License 2.0](LICENSE), as stated in
section 5 of the licence. There is no separate contributor agreement.
