# Contributing to GameReader

Thanks for helping. For anything larger than a small fix, please discuss it on
[Discord](https://discord.gg/ht9dfanaRE) first, so you don't spend time on something that
is already being worked on.

## Set up

Follow the [development guide](docs/development.md). On Linux, start with
[docs/linux.md](docs/linux.md).

## Before you change code

- [CONSTITUTION.md](CONSTITUTION.md) — design principles and code standards.
- [docs/rust-style-guide.md](docs/rust-style-guide.md) — Rust style.
- `AGENTS.md` — most crates and larger frontend areas have one that describes their
  contracts. Read the relevant file and update it with your change.

## Before you open a pull request

Run the checks for the parts you changed.

Rust:

```sh
cargo fmt --all
bun run quality:rust     # fmt, clippy, audit, deny, rustdoc
cargo test --workspace
```

Frontend:

```sh
bun run quality:ui       # format, lint, type check, tests with 80% coverage
```

`bun run quality:rust` needs `cargo-audit` and `cargo-deny`; install them with
`pwsh bin/install-rust-tools.ps1`.

Also:

- Run `bun run bindings` after you change a Tauri command or a type it uses, and commit
  the updated `src/lib/bindings.ts`.
- Add or update tests for behaviour you change.
- For player-facing changes, suggest a short Polish release note in the PR.
  Add player-facing changes under `## [Niewydane]` in [CHANGELOG.md](CHANGELOG.md).
- Report security problems [privately](SECURITY.md).
- Keep pull requests focused on one change.

## What CI checks

Every PR runs frontend tests with coverage, Rust tests, Clippy and rustdoc on
Linux and Windows, Windows binding verification, formatting and dependency
checks, workflow validation, Flatpak input checks and release fixtures.
Changes to packaging inputs also trigger a test build for all three packages.
The quick checks run first; the platform suites and package builds start only
after them, so fix a formatting or frontend failure before expecting Rust results.
See the [CI guide](docs/development.md#ci). Wait for **PR checks** to pass.

## Testing the app

GameReader is a desktop app. Test it with `bun run tauri dev`; the Vite server in a
browser has no backend and does not behave like the app.

## License of contributions

By submitting a contribution you confirm that you have the right to submit it, and you
agree that it is licensed under the project's
[PolyForm Noncommercial License 1.0.0](LICENSE).

You also give the owners of the [GameReader-pl](https://github.com/GameReader-pl)
organization on GitHub (the "maintainers") a non-exclusive, transferable license to your
contribution that:

- covers copying it in whole or in part, by any means and in any form; translating,
  adapting and otherwise changing it, and using and distributing the changed versions;
  and distributing it, including publishing it online, lending and renting;
- lets them license it to others under any terms, including commercial ones;
- is worldwide, free of charge and granted for the full term of copyright; and
- cannot be terminated or withdrawn.

You keep the copyright to your work.

Why: the maintainers may offer commercial licenses, which only works if they can cover
every line of the code without asking each contributor again.
