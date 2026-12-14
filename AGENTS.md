# Agent guide

**react-doc-core-rust** is the local backend of react-doc written in Rust: the part of react-doc's development server that keeps data (the asset layer, the frontend objects, the config layers), as a library an app embeds, a command line and an http server. react-doc itself is in another repository (`@react-doc/`, the main project); this repository follows it and never leads it.

| read | for |
| --- | --- |
| [`doc/core.md`](doc/core.md) | what the core is, its layers, how it is held to react-doc |
| [`doc/core_embed.md`](doc/core_embed.md) | the library as an app embeds it: its api, an example |
| [`doc/core_status.md`](doc/core_status.md) | every module of react-doc's local backend and its state here; the order to continue in; the traps |
| `@react-doc/main/doc_page_impl_asset.md`, `doc_page_impl_obj_frontend.md`, `doc_page_impl_type.md`, `doc_page_impl_desktop.md` | the design this core implements: it has no design of its own |

## Aligned to one commit

**The core is consistent with one commit of the react-doc main project at a time, and says which.**

- `react-doc-align.yaml` at the root records that commit (hash, subject, date, whether the checkout had uncommitted changes).
- **Every commit message of this repository names the commit of react-doc it is consistent with**, first: `align with react-doc ef7d7d0: <what, highly summarized, one line>`. A commit that only continues the port without react-doc having moved names the same commit again.
- Aligning again: read what changed in react-doc since the recorded commit (`git -C <react-doc> log <commit>..HEAD -- main/frontend/plugin main/frontend/src/lib package/app-config`), change the core, run every test below, then rewrite `react-doc-align.yaml` and `doc/core_status.md` in the same commit.
- Commit and push only when asked.

## What every change keeps

- **The files are react-doc's.** What the core writes, react-doc reads, and the other way round: the same `item.yaml`, the same item lists, the same events, the same refusals with the same codes. A behaviour is changed here only because react-doc has it; what react-doc does not have is said to be the core's own in its doc comment (`item_purge`).
- **One shape for every answer**: `{ code, message?, data? }` (`core/src/answer.rs`; the codes are the asset layer's). The http server answers as react-doc's middleware does (`{ code, data, message }`).
- **Every capability is an api of the registry** (`core/src/api.rs`); the command line and the http server add no logic. A route react-doc has keeps its name and its arguments.
- **The library names nobody who uses it**: no app, no product, no project in the code, the tests or the documents.
- **Names**: the principal first (`item_text_write`, `version_list_of`, `partition_create`), similar things with the same prefix; the words of react-doc (item, version, head, record, partition, kind, entry).
- **A change is held to react-doc by a test**, not by reading: `tests/parity/` runs react-doc's own plugin code beside the core.

## Tests

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --features server                 # the library: units, the object layer, the config cases
node tests/parity/parity-run.mjs             # against react-doc's plugin code (needs its checkout: REACT_DOC_DIR,
                                             #   else ../../react-doc, with its node_modules)
cargo xwin check --target x86_64-pc-windows-msvc --features server     # it builds for Windows
```

`core/tests/fixture/app-config-case.json` is a copy of the contract of react-doc's package app-config; a test fails when it is no longer the checkout's.
