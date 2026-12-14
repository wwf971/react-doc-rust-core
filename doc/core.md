<!-- What react-doc-core-rust is: its layers, what it keeps on disk, how it is held to react-doc. Children: core_embed.md (the library in an app), core_status.md (the state of the port) -->

# The core

react-doc's local backend is its development server: vite plugins written in TypeScript (`@react-doc/main/frontend/plugin/`) that collect documents, serve the page, and keep its data in files. This repository writes that backend again in Rust, part by part, **starting with what keeps data**, because that part is what an app needs without react-doc running: a desktop app built on react-doc keeps its semantic model as frontend objects and writes their files itself (`@react-doc/main/doc_page_impl_desktop.md`).

<!--renderComp=DiagramText-->
```text
  an app (Rust)        the command line         the page (through vite)
      │ in process          │ call <route>           │ http /__doc-asset/*
      ▼                     ▼                        ▼
  ┌──────────────────────────────────────────────────────────┐
  │ api.rs      every capability an api: call(route, args)    │
  ├──────────────────────────────────────────────────────────┤
  │ app_config/ config layers of an app, stacked              │
  │ object/     frontend objects: entry, item lists, partitions│
  │ type_file   types: partitions and kinds of a type         │
  │ doc_page    the folder of a doc page, its entry, its store │
  │ asset/      items, versions, the local store over folders │
  │ id, time, yaml, file, lock, answer                        │
  └──────────────────────────────────────────────────────────┘
      │
      ▼
  the folder of a doc page: plain files, the storage type file-tree
```

## What it keeps on disk

Nothing of its own: the files are react-doc's, read and written as its asset layer keeps them (`@react-doc/main/doc_page_impl_asset.md#the-local-store-folders-fully-reflected`, `doc_page_impl_obj_frontend.md#the-folder-of-an-object`).

```text
{docPage}/.doc-page/
  entry.yaml, source.yaml, side-panel.yaml       made by doc-page/ensure for a folder that has none
  type.yaml                                      read: the types the doc page declares
  asset/{itemId}--{name}/                        the items of its documents (the default folder of the store)
  object-frontend/{id}--{name}/
    object.yaml                                  id, entry; isDeleted
    type.yaml                                    read: the types the object brings along
    item/{entryId}/                              the entry asset
    item/{partition}/item-list.yaml              the records of the items below
    item/{partition}/{group}/{itemId}/           an item:
      item.yaml                                    its metadata, versionList, eventList
      {versionId}.{fileExt}                        the bytes of one version
      {versionId}.metadata.yaml                    the metadata of one version, when it has any
      *.bak                                        what a file held before it was rewritten
```

## The layers

| layer | module | what it is in react-doc |
| --- | --- | --- |
| answers | `answer.rs` | `AssetError` and its codes: -1 bad request, -2 changed since read, -3 not found, -4 read-only, -5 owned by an object, -6 storage point unusable |
| ids, times | `id.rs`, `time.rs` | `plugin/id-ms48.ts`, `src/lib/time-text.js`: `w5j7ozoijzl`, `20261212_02252200+09` |
| files | `file.rs`, `yaml.rs` | `fileWriteSafe` (`.bak`, `.tmp`, rename); YAML read into JSON values in key order, written in block style by a writer of the core's own |
| one item | `asset/item.rs` | the item part of `plugin/doc-asset-store.ts` over the driver `doc-asset-storage-file-tree.ts`: create, update (in place, new version, `hashBase`), delete and restore, locks, checkout, version delete, aliases, dependencies, version metadata |
| the store | `asset/store.rs` | `assetStoreCreate`: folders, groups, items found by id or name, unique names, managers, moves, the folders an object owns (`asLayer`) |
| types | `type_file.rs` | `plugin/doc-type-config.ts` as far as objects need it: `typeList`, `extendList`, `partitionList`, `kindList` with the content of a kind |
| the doc page | `doc_page.rs` | the entry found by the convention (`doc_page_impl_dir.md`), the scaffold of `react-doc init page`, the store of a doc page |
| objects | `object/` | `plugin/doc-object-frontend.ts` and `src/lib/doc-object-frontend.js`: an object made, its entry, its item lists, its items placed by partition and kind, its partitions |
| config layers | `app_config/` | the package app-config: `AppConfigData.js`, held to `app-config-case.json` |
| apis | `api.rs`, `server.rs`, `bin/` | `plugin/doc-asset-server.ts`: the routes of `/__doc-asset` |

**A handle keeps nothing read.** Every call reads the folder as it stands, so a change made by another process (react-doc's development server, a second window of an app, a person) is seen by the next call, and there is no cache to invalidate. A doc page of a few thousand items is read in milliseconds; a store much larger than that wants an index, which is a later step.

**One writer at a time in a process** (`lock.rs`): every write of the object layer takes one lock. Between processes there is no lock, as in react-doc; a write of the head can carry the hash it started from (`hashBase`) and is refused with -2 when the head changed.

## Held to react-doc

The core has no specification of its own: react-doc's code and documents are the specification, at the commit `react-doc-align.yaml` names. Three things hold it there:

| | |
| --- | --- |
| `cargo test` | the library by itself: every write and what it leaves on disk; the 17 cases of the config stack |
| `tests/parity/` | react-doc's own plugin code beside the core: **what the core writes, react-doc reads** (every item answered the same by both, and react-doc writes on into it); **one sequence of some 70 requests run against both**, each in a doc page of its own, the answers and the files compared whole, ids and times aside; **the http server** answering as the middleware does |
| a copy compared | `core/tests/fixture/app-config-case.json` and the type of app-config are compared with the checkout's: a change there fails the test until the core follows |

## The apis

`react-doc-core routes` lists them. A route react-doc's development server has keeps its name and arguments (`item/get`, `item/update`, `version/alias/set`, `object-frontend/asset/create`, …); the core adds what an app or a script needs and the page asks otherwise: `doc-page/ensure`, `doc-page/get`, `object-frontend/list`, `object-frontend/get`, `object-frontend/asset/read`, `object-frontend/asset/write`, `object-frontend/asset/purge`, `app-config/stack`, `app-config/value/set`. Every call names its doc page (`page`: its folder).

Over http (`serve`) the routes stand under `/__doc-asset`, GET for a read with its arguments in the query, POST for a write with a JSON body; the answer is `{ code, data, message }` with the http status following the code, and `GET /item/data` serves the bytes of a version with their media type.

## What is not here yet

The documents of a doc page (source rules, the side panel, in-place editing, relocation, managed documents), the page's own module generation, the storage types other than file-tree, the service backend: [core_status.md](core_status.md) lists every module with its state and the order to continue in.
