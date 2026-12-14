# react-doc-core-rust

The local backend of react-doc in Rust: what react-doc's development server does for the data of a doc page (asset items with versions, frontend objects, config layers), as

- **a library** (`core/`, crate `react-doc-core`) an app with a Rust backend embeds to keep its data as react-doc keeps it, with no react-doc process: [`doc/core_embed.md`](doc/core_embed.md);
- **a command line** (`react-doc-core call <route> …`): every capability an api, called by its route;
- **an http server** (`react-doc-core serve`, feature `server`): the routes of the development server's asset endpoint, answered the same.

It is consistent with one commit of react-doc at a time (`react-doc-align.yaml`). It is **not** the whole local backend yet: what is ported, what is not, and the order to continue in are in [`doc/core_status.md`](doc/core_status.md).

```text
Cargo.toml                the workspace
react-doc-align.yaml      the commit of react-doc the core is consistent with
core/                     the crate react-doc-core
  src/answer.rs           { code, message?, data? }, the codes
  src/id.rs, time.rs, file.rs, yaml.rs, lock.rs
  src/asset/              the asset layer: one item (item.rs), the local store over folders (store.rs)
  src/type_file.rs        type.yaml as far as objects need it
  src/doc_page.rs         the folder of a doc page: its entry, its types, its store
  src/object/             frontend objects: entry and item lists (entry.rs), the object (frontend.rs)
  src/app_config/         the config layers of the package app-config: the stack (data.rs), in an object (object.rs)
  src/api.rs              every capability an api: call(route, args)
  src/server.rs           the routes over http (feature server)
  src/bin/react-doc-core.rs
  tests/                  the object layer, the config cases (fixture/app-config-case.json)
tests/parity/             the core beside react-doc's own plugin code
doc/                      core.md, core_embed.md, core_status.md
```

## Using it

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --features server

target/debug/react-doc-core routes
target/debug/react-doc-core call doc-page/ensure --page /tmp/my-doc '{"title":"My doc"}'
target/debug/react-doc-core call object-frontend/create --page /tmp/my-doc '{"name":"Notes"}'
target/debug/react-doc-core call object-frontend/list --page /tmp/my-doc
target/debug/react-doc-core serve --page /tmp/my-doc --port 45420      # http://127.0.0.1:45420/__doc-asset/item/list?store=local
```

`--type-file <type.yaml>` (any number) names the type files of the packages the doc page imports, so the core knows their partitions and kinds.

## Tests

```sh
cargo test --features server
node tests/parity/parity-run.mjs     # needs a checkout of react-doc (REACT_DOC_DIR, else ../../react-doc)
```
