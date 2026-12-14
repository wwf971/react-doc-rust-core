<!-- The state of the port: every module of react-doc's local backend, what it does, its size, and what the core has of it; what vite hands to python; the order to continue in; the traps found. Parent document: core.md -->

# The state of the port

As of the commit `react-doc-align.yaml` names. Sizes are lines of the source in react-doc (`@react-doc/main/frontend/plugin/`, `cli/`, `@react-doc/main/service-backend/`): about 21 000 lines of TypeScript for the development server and its command line, 5 200 of python for the service backend. The core is about 6 500 lines of Rust (its tests included) and covers **the data half**: the asset layer, the frontend objects, the types they need, the config layers. **The document half** (the source of a page, its side panel, editing in place) and the page's own module generation are not started.

| state | means |
| --- | --- |
| **ported** | the core does what the module does, held by a test against react-doc |
| **partly** | the part named is done; what is missing is said |
| **not ported** | nothing of it is in the core |
| **stays** | belongs to vite or to node by its nature: not to be ported |

## What vite hands to python today

**One thing: the service api.** `plugin/doc-service-server.ts` forwards every request under the service endpoint (`/__doc-service/*`) unchanged to the **service backend**, a python http server of its own (`main/service-backend/server.py`), which it can also start (`service.launch: true` of `config.yaml`, `python3 server.py --config {backendConfigFile}`) and stops when it exits. The backend runs the service runtime kernel: service templates and instances, their scripts, the object and type registries of the backend. One route is the plugin's own (`registry/docpage/sync`: it tells the backend which doc pages the page has loaded).

**Nothing else goes to python.** Documents, the side panel, editing, asset items, frontend objects, types, packages, the PDF print and the api bridge are all answered by node inside vite. A page with no `service` section in its `config.yaml` never starts or reaches python at all.

So a Rust core has two different things to replace: the node middlewares (this table), and, separately and later, the python service backend, which already stands behind an http boundary of its own and could stay as it is for a long time.

## Every module

In the order to continue in: the first group is what the core has, each following group what to take next.

### 1. The data layer (what the core has)

| module | lines | what it does | state in the core |
| --- | --- | --- | --- |
| `plugin/id-ms48.ts` | 33 | ms_48 ids | **ported** (`id.rs`) |
| `src/lib/time-text.js` (`timeTextGet`) | — | times with their zone | **ported** (`time.rs`); `timeTextDisplay` is the page's |
| `plugin/doc-asset-storage-file-tree.ts` | 144 | the driver of the storage type file-tree: an item a folder, a version a file | **ported** (`asset/item.rs`, the scan in `asset/store.rs`); `infoGet` (sizes of a folder) not |
| `plugin/doc-asset-store.ts` | 2267 | the local store: folders, items, versions, locks, aliases, dependencies, moves, managers, features, partitions bound to storage points, the snapshot of a build, the config file of the folders | **partly**. Done: `itemList`, `itemGet`, `itemGetByName`, `itemFind`, `versionDataGet`, `itemCreate`, `itemUpdate`, `itemDelete`, `itemRestore`, `itemMetaSet`, `itemMove`, `groupMove`, `versionCheckout`, `versionDelete`, `itemLockSet`, `versionLockSet`, `versionAliasSet`, `versionMetadataSet`, `dependencyListGet` / `Set` / `Add` / `Remove`, `dependentListGet`, the owner and layer checks (-4, -5). Missing: `folderInfoList`, `docPageInfoList`, `folderSet` and the reading of `asset.yaml` (`assetConfigOfDocPageListGet`: the store of the core is always `.doc-page/asset` plus the item folder of each object); `snapshotBuild`, `referenceTextGet`, `dependencySourcePathList` (a build's); `partitionStorageSet`, `partitionItemImport`, `partitionCompact`; the check of `feature` against the registry of features (`doc-asset-feature.js`: the core keeps the mapping as it is written); a `docPath` choosing the default folder; items moved between two storage types |
| `plugin/doc-asset-storage.ts` | 764 | the asset storage layer: storage types and points, `partition.yaml`, which point a partition is bound to | **partly**: `partition.yaml` is read only to know that a partition is not file-tree's (its items are then not listed, a write answers -6). Storage points (`asset-storage.yaml`), binds, changing the storage of a partition: not ported |
| `plugin/doc-asset-storage-file-pack.ts` | 350 | the driver of the storage type file-pack: the items of a partition merged into pack files | **not ported** (not even read) |
| `plugin/doc-type-config.ts` | 450 | the types declared in yaml | **partly**: `typeList` with `extendList`, `partitionList`, `kindList` and the content of a kind (form, languages, media types, extensions, size); the entry's `type` section. Missing: modes, portals, `summaryKeyList`, the registry of kinds as types (`kindTypeListAdd`), a kind's content inherited from another kind (`extendList` of a kind), the schema of data (`objectFrontendSchemaRead` / `Check`: a subset of JSON Schema, ~200 lines in `src/lib/doc-object-frontend-kind.js`), `definedBy`, the types of packages found by `packageList` (the caller names their `type.yaml`: `--type-file`, `type_file_add`) |
| `plugin/doc-object-frontend.ts` + `src/lib/doc-object-frontend.js` | 1277 + ~900 | the frontend object layer: the declarations of a doc page, the structural writes, the item lists | **partly**. Done: objects with a folder of their own read from the folder; `create`, `delete`, `meta/set`, `asset/create`, `asset/remove`, `asset/attach` (an item in the folder of the object), `asset/move`, `asset/meta/set`, `partition/create`, `/rename`, `/delete`; entries and item lists parsed, merged and written; the place of a write by partition and kind; the git ignore check. Missing: **`GET object-frontend/config` and the `config` every write answers** (the declarations of the whole page: its doc pages, objects, lists, types, portals: what the page reads); `register`; `asset/group/move`; `asset/remove` with `isAssetKept`; attach from another folder or another object (`isOwnerReplaced`); `partition/storage/set`, `/item/import`, `/compact`; objects without a folder (`objectList` of `object-frontend.yaml`, `folderList`); `portal.yaml`; the documents of an object (`objectFrontendDocFind`); the asset path patterns (`doc-object-frontend-asset-path.js`, ~700 lines: unordered groups and choices; the core keeps a pattern as written and compares paths as texts) |
| `plugin/doc-asset-server.ts` | 464 | the asset api over http (`/__doc-asset`) | **partly**: every item, version and dependency route, and the object routes above, with the same status codes; `GET /item/data`. Missing: `GET /status`, `POST /folder/set`, `GET /usage/list` (a question about documents), `POST /test-case/result/set` and the guard of a test case's history on `item/update` (a component's own rule living in the server) |
| `package/app-config/…/AppConfigData.js` | 311 | the stack of config layers | **ported** (`app_config/data.rs`, the 17 cases); `appConfigValueFromText`, `appConfigValueText` are the mode's |

### 2. Next: what makes the asset endpoint whole

With these the core answers every request of `/__doc-asset`, and the thin vite layer becomes possible for that endpoint ([below](#the-thin-vite-layer)).

| module | lines | what it does | state |
| --- | --- | --- | --- |
| `doc-object-frontend.ts`: `objectFrontendConfigOfDocPageListGet`, `objectFrontendConfigForPage` | ~300 | the declarations the page reads | **not ported**: needs the doc pages of a workspace (`doc-entry.ts`, below) and the whole type registry |
| `doc-asset-store.ts`: `assetConfigOfDocPageListGet`, `folderSet`, `folderInfoList` | ~400 | `asset.yaml`, the folders of the store | **not ported** |
| `doc-asset-storage.ts`, `doc-asset-storage-file-pack.ts` | 1114 | storage points, file-pack | **not ported** |
| `src/lib/doc-asset-feature.js` | — | the registry of item features | **not ported** |
| `doc-object-frontend-asset-path.js` | ~700 | asset path patterns | **not ported** |
| `doc-object-frontend-kind.js`: the schema | ~250 | the data of a kind checked against its schema | **not ported** |

### 3. The workspace and the entry

Everything below reads the workspace through these; port them before any of group 4.

| module | lines | what it does | state |
| --- | --- | --- | --- |
| `plugin/doc-entry.ts` | 1629 | the workspace, its doc pages, the entry of each and the yaml files it reaches | **not ported** (the core finds one entry by the convention and reads its `type` and `source` sections) |
| `plugin/doc-package.ts` | 240 | the packages a workspace imports | **not ported** |
| `plugin/doc-comp-config.ts` | 446 | the components of a doc page (`comp.yaml`) | **not ported** |
| `plugin/doc-config-source.ts` | 93 | source and document levels of the config system | **not ported** |
| `plugin/doc-auth-config.ts` | 128 | the auth kinds a package brings | **not ported** |
| `plugin/doc-api-config.ts` | 147 | the apis a doc page declares in yaml | **not ported** |
| `plugin/doc-hotkey.ts` | 270 | the keyboard maps | **not ported** |
| `plugin/doc-service-backend-config.ts` | 288 | the service backends of a page | **not ported** |
| `plugin/doc-playground.ts` | 150 | playground documents | **not ported** |
| `plugin/doc-tag-source.ts` | 59 | tags declared by source rules | **not ported** |
| `plugin/doc-workspace-edit.ts` | 184 | a change of the workspace file | **not ported** |

### 4. The documents: source, side panel, editing

| module | lines | what it does | state |
| --- | --- | --- | --- |
| `plugin/doc-source.ts` | 2915 | the vite plugin itself: config loading, the source scan, the generated modules, the source middleware, the wiring of every other middleware | **not ported**; its vite hooks (`resolveId`, `load`, `transform`, HMR) **stay** in vite. What can move: `loadConfigDoc`, `scanSourceDirs`, `docSourceMiddlewareCreate`, `sourceFileCreate` |
| `plugin/doc-source-exclude.ts`, `doc-source-access.ts`, `doc-source-file.ts`, `doc-source-dependency.ts`, `doc-link-index.ts` | 862 | the exclude rules, one door to a document's text, deleting files, the files a document references, the link index | **not ported** |
| `plugin/doc-yaml-edit.ts`, `doc-yaml-runner.ts`, `doc-edit-lines.ts` | 1356 | yaml files edited line by line, keeping comments | **not ported**. The core writes yaml files whole; where react-doc edits one in place (`object.yaml`'s `isDeleted`) the core does the same line edit by hand |
| `plugin/doc-edit-server.ts` | 948 | the edit api (`/__doc-edit`) | **not ported** |
| `plugin/doc-edit-history.ts` | 339 | undo and redo, per document, in memory | **not ported** |
| `plugin/doc-side-panel-move.ts`, `-node.ts`, `-text.ts`, `doc-sidebar-effective.ts` | 661 | the side panel changed in its yaml files | **not ported** |
| `plugin/doc-relocate.ts` | 662 | files moved or renamed with every reference kept | **not ported** |
| `plugin/doc-managed-store.ts`, `doc-managed-source.ts` | 755 | managed documents and their virtual roots | **not ported** |
| `plugin/doc-attachment.ts` | 291 | the files components name, collected for a build | **not ported** |

### 5. What stays with node, and the command line

| module | lines | what it does | state |
| --- | --- | --- | --- |
| `plugin/doc-api-server.ts` | 184 | the api bridge: a call from outside handed to a page open in a browser | **stays** (it speaks to vite's websocket); its answer shape is the core's |
| `plugin/doc-pdf-server.ts` | 243 | a page printed to PDF by a headless browser | could be ported (it starts a browser), no need |
| `plugin/doc-service-server.ts` | 587 | forwards `/__doc-service` to the python service backend, starts it | forwarding **stays** a transport; nothing to port until the service backend itself is |
| `plugin/doc-build-slim.js` | 118 | what a build of one file leaves out | **stays** (a build step of vite) |
| `cli/doc-cli.js` | 838 | `react-doc dev`, `build`, `init`, `pack`, … | **partly**: `init page` is `doc-page/ensure` (the same files, without the scaffold's comments). `dev` and `build` are vite's |
| `cli/doc-migrate.js` | 384 | a doc page of a former layout migrated | **not ported** |
| `cli/doc-remote.js` | 402 | a version pushed to the remote backend | **not ported** |

### 6. The service backend (python)

| module | lines | what it does | state |
| --- | --- | --- | --- |
| `service-backend/server.py` | 314 | the http server of the service apis | **not ported** |
| `service-backend/service_runtime.py` | 2002 | the kernel, templates and instances, the calls | **not ported** |
| `service-backend/service_define.py` | 1496 | what the script of a service is and exposes | **not ported**: services are python scripts; a Rust runtime would still run them in python |
| `service-backend/service_object.py` | 956 | the object and type registries of the backend | **not ported** |
| `service-backend/service_kernel.py`, `service_util.py` | 400 | the kernel's own parts; ids, times, yaml | `service_util.py` has its like in `id.rs`, `time.rs`, `yaml.rs` |

## The thin vite layer

**Not done, on purpose**: it is worth doing once the core answers a whole endpoint, and of `/__doc-asset` it does not answer `GET /status`, `GET /object-frontend/config`, nor the `config` the page reads from every write of the object layer (group 2). Handing over only some routes of one endpoint would leave two implementations answering one page, which is the state to avoid. Nothing was changed in the react-doc repository.

What it is, when group 2 is done:

1. In `docSourcePlugin.configureServer` (`plugin/doc-source.ts`, where `docAssetMiddlewareCreate` is installed), when the environment names the core (`REACT_DOC_CORE_RUST=http://127.0.0.1:45420`, or the path of the binary to start with `serve --page … --port …`), install instead a middleware of some 40 lines forwarding `{docAssetEndpoint}/*` to it unchanged, as `doc-service-server.ts` forwards to python (`serviceRequestForward` is the model: body piped, status and headers passed back, 503 with `{ code: -5 }` when nothing answers). Off by default.
2. The page is told of changes by the file watcher already (`doc-asset-change`), whoever wrote the files: nothing to add.
3. The core's `serve` takes one doc page (`--page`); the development server serves a workspace of several. `serve` must take the workspace (`config.yaml`) and read its doc pages (`doc-entry.ts`, group 3) before the handoff is complete for a workspace.
4. Hold it with the parity test run through vite's middleware stack once, both ways.

## Traps

- **A bytes item of an object says `lang: ''`.** `object-frontend/asset/create` reads a missing `lang` as `yaml`, and a kind of bytes then refuses the item ("it is a file (bytes), not a text in yaml"). The core's api does the same; the library's `ObjectItemCreate::bytes` says `''`.
- **The codes are the asset layer's, not those of the apps' backends**: here -2 is *changed since read* and -3 *not found*. An app's own backend may number its refusals otherwise (-2 not found, -3 conflict is common); a caller mapping codes must not mix the two.
- **The events of an item**: a new version is `versionCreate` (the page drops an event type it does not know when it reads `item.yaml`, so another word would lose the record). The list is never cut: an item rewritten in place many times a day grows its `eventList` without bound, in react-doc too.
- **In place keeps a `.bak` of the bytes**: an item of bytes rewritten in place holds its file twice. Large files that change are better written as new versions and the old ones removed (`version_remove`), or never rewritten.
- **`String(value)` of the page**: an id or a hash written by hand without quotes that reads as a number (`12345678901`, `1e5`) is a number to a YAML reader. The core's writer quotes every text a YAML 1.1 or 1.2 reader would read as something else (numbers, `yes`, `2026-12-12`, `12:30`), and its reader takes a number where a text is expected as its digits.
- **The yaml text of the core is not byte for byte the page's** in general (the page's library folds long lines and chooses quotes its own way), but for an entry asset it is where it matters: the hash of the entry is the `hashBase` of the next write, and the parity test compares sizes and hashes of entries written by both.
- **Deleting an object marks its entry deleted too** (every item declaring it): `object_open` of a deleted object is -3, and its folder stays.
- **`item_attach` refuses a deleted item** (restore it first: `item_restore` of the library does both), as the page does.
- **The partition of a write is the type's default** unless one is named; `asset/move` (`item_place_set`) takes the place as it is said and adds no default partition.
- **A partition kept out of git**: the page asks `git check-ignore` before every write into it. The library does not unless the doc page says so (`is_git_ignore_checked`); the command line's `serve` does.
- **`serde_yaml` is deprecated upstream** (0.9.34, no longer maintained). The core uses it for reading alone, behind `yaml.rs`; replacing it touches that one file.
- **Time zones of half hours**: the page writes the zone in whole hours, rounded as JavaScript rounds (`+05` for +05:30, `-04` for -03:30). The core writes the same; a python writer of the same files writes `+0530`.
- **The id of a folder is what stands before `--`**: an object folder whose name does not start with its id is no object (left out by both); never rename such a folder by hand to something else.
