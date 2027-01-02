# vibeHarness

Personal desktop app to work with several AI models: Mistral, Claude, OpenAI, Gemini and local ones with [Ollama](https://ollama.com/). In development: see the [roadmap](docs/plan/roadmap.md).

## Setup on Windows

1. [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with C++".
2. [Rust](https://rustup.rs/) with the MSVC toolchain. The version is read from `rust-toolchain.toml`.
3. [Node.js 26](https://nodejs.org/), for the UI.
4. `cargo install cargo-llvm-cov cargo-deny --locked`

## Run

```sh
npm --prefix ui ci
cd app && ../ui/node_modules/.bin/tauri dev
```

## Check

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo llvm-cov --workspace --fail-under-lines 80   # also updates ui/src/app/generated
cd ui && npm run lint && npm test -- --watch=false
```

Commit rules: [commit-policy.md](docs/commit-policy.md).
