# Contributing

Open an issue before a larger change, so that nobody works for nothing.

Before a pull request, run what the automatic checks run. No Discord account is needed:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build && node tests/run.mjs target/debug/guildwright
```

A few rules keep the project safe:

- Tools are typed. There is no tool that calls any Discord address.
- A tool that changes something only builds plan steps; `src/plan.rs` checks, previews and runs them.
- Check what the **user** may do, not only the bot. Discord checks only the bot.
- Anything that deletes, gives power or reaches many people calls `.risk(...)`, so that a person approves it.
- Every new tool is used in `tests/tools.test.mjs`. Every way to abuse it gets a test too.
- Never log or return tokens, webhook addresses or message contents.
