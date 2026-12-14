// The core held against react-doc itself. Run by parity-run.mjs, in react-doc's frontend folder.
//
//   1. what the core writes is read by react-doc's plugin code (the store, the object layer, the
//      asset middleware), every item the same on both sides; and react-doc writes on into it
//   2. one sequence of requests, run against react-doc's middleware and against the core, each
//      in a doc page of its own: the same answers and the same files (ids and times aside)
//   3. the http server of the core answers the routes as the middleware does
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';

const reactDocDir = process.env.REACT_DOC_DIR;
const coreBin = process.env.REACT_DOC_CORE_BIN;
const pluginOf = (name) => import(pathToFileURL(path.join(reactDocDir, 'main', 'frontend', name)).href);
const { assetStoreCreate } = await pluginOf('plugin/doc-asset-store.ts');
const { docAssetMiddlewareCreate } = await pluginOf('plugin/doc-asset-server.ts');
const { docAssetConfigLoad, loadConfigDoc } = await pluginOf('plugin/doc-source.ts');
const { objectFrontendConfigOfDocPageListGet } = await pluginOf('plugin/doc-object-frontend.ts');
const { objectFrontendAssetListMerge, objectFrontendEntryParse } = await pluginOf('src/lib/doc-object-frontend.js');

const TYPE_YAML = [
  'typeList:',
  '  - id: demo.shelf',
  '    label: Shelf',
  '    partitionList:',
  '      - { id: example, label: Example }',
  '      - { id: real, label: My data, isDefault: true }',
  '    kindList:',
  '      - { id: book, label: Book, content: { form: data, langList: [yaml] }, pathPrefix: /book/, groupPath: book }',
  '      - { id: cover, label: Cover, content: { form: bytes } }',
  '      - { id: note, label: Note, content: { form: text, langList: [md] } }',
  '',
].join('\n');

function fixtureCreate() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'react-doc-core-parity-'));
  const pageDir = path.join(dir, 'page');
  fs.mkdirSync(path.join(pageDir, '.doc-page'), { recursive: true });
  fs.writeFileSync(path.join(pageDir, 'a.md'), '# A\n');
  fs.writeFileSync(path.join(pageDir, '.doc-page', 'entry.yaml'), [
    'docEntry:', '  title: Fixture', 'source:', '  - action: addFolder', '    alias: docs', '    path: ..', '    collect: recursive',
    'sidePanelById:', '  main:', '    tree:', '      - doc: ~docs/a.md', '',
  ].join('\n'));
  fs.writeFileSync(path.join(pageDir, '.doc-page', 'type.yaml'), TYPE_YAML);
  fs.writeFileSync(path.join(dir, 'config.yaml'), ['docEntry:', '  dir: ./page', ''].join('\n'));
  return dir;
}

function configGet(dir) {
  const configFile = path.join(dir, 'config.yaml');
  const configDoc = loadConfigDoc(configFile);
  const assetFolderByAlias = new Map(docAssetConfigLoad(configFile).docPageList.map((docPage) => [docPage.alias, docPage.folderDefault]));
  return objectFrontendConfigOfDocPageListGet(configDoc.docEntry.docPageList, dir, assetFolderByAlias, configDoc.typeDeclared.typeList);
}

function middlewareCreate(dir) {
  return docAssetMiddlewareCreate({
    endpoint: '/__doc-asset',
    storeGet: () => assetStoreCreate(docAssetConfigLoad(path.join(dir, 'config.yaml'))),
    rootAbsPathByPathGet: () => new Map([['~page:docs', path.join(dir, 'page')]]),
    usageScan: () => [],
    objectFrontendConfigGet: () => configGet(dir),
  });
}

function queryOf(args) {
  const text = new URLSearchParams(Object.entries(args ?? {}).map(([key, value]) => [key, String(value)])).toString();
  return text ? `?${text}` : '';
}

// one request against react-doc's middleware: { status, body }
function nodeRun(dir, method, route, args) {
  const middleware = middlewareCreate(dir);
  return new Promise((resolve) => {
    const req = new EventEmitter();
    req.method = method;
    req.url = `/__doc-asset/${route}${method === 'GET' ? queryOf(args) : ''}`;
    const res = { statusCode: 200, setHeader: () => {}, end: (text) => resolve({ status: res.statusCode, body: Buffer.isBuffer(text) ? text : JSON.parse(String(text)) }) };
    middleware(req, res, () => resolve({ status: -1, body: undefined }));
    if (method === 'POST') {
      process.nextTick(() => {
        req.emit('data', Buffer.from(JSON.stringify(args ?? {})));
        req.emit('end');
      });
    }
  });
}

// one api of the core called through its command line: { code, message?, data? }
function coreRun(dir, route, args) {
  try {
    return JSON.parse(execFileSync(coreBin, ['call', route, '--page', path.join(dir, 'page'), JSON.stringify(args ?? {})], { encoding: 'utf-8' }));
  } catch (error) {
    if (error.stdout) return JSON.parse(error.stdout);
    throw error;
  }
}
const coreData = (dir, route, args) => {
  const answer = coreRun(dir, route, args);
  assert.equal(answer.code, 0, `${route}: ${answer.message}`);
  return answer.data;
};

const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0, 255, 1, 2, 3]);

test('what the core writes, react-doc reads: every item the same on both sides', async () => {
  const dir = fixtureCreate();
  const { id } = coreData(dir, 'object-frontend/create', { typeId: 'demo.shelf', name: 'Shelf of the core', description: 'made by the core', metadata: { order: ['a', 'b'], note: 'a: b' } });
  const book = coreData(dir, 'object-frontend/asset/create', { id, kind: 'book', name: 'Dune', pathList: ['/book/sci-fi/dune', '/author/frank-herbert/dune'], text: 'title: Dune\nyear: 1965\n' });
  const cover = coreData(dir, 'object-frontend/asset/create', { id, kind: 'cover', key: 'cover-dune', partition: 'example', lang: '', dataBase64: PNG.toString('base64'), contentType: 'image/png', fileExt: 'png' });
  const note = coreData(dir, 'object-frontend/asset/create', { id, kind: 'note', lang: 'md', partition: 'example', groupPath: 'note/deep', text: '# 日本語のノート\n' });
  coreData(dir, 'object-frontend/asset/write', { id, key: book.key, text: 'title: Dune\nyear: 1965\nread: true\n', mode: 'newVersion', note: 'read it' });
  const versionFirst = coreData(dir, 'item/get', { store: 'local', itemId: book.itemId }).item.versionList[0].versionId;
  coreData(dir, 'version/alias/set', { store: 'local', itemId: book.itemId, versionId: versionFirst, alias: 'as bought' });
  coreData(dir, 'version/lock/set', { store: 'local', itemId: book.itemId, versionId: 'as bought', isLocked: true });
  coreData(dir, 'object-frontend/asset/meta/set', { id, key: book.key, name: 'Dune (1965)' });
  coreData(dir, 'item/meta/set', { store: 'local', itemId: note.itemId, saveMode: 'newVersion' });

  // the declarations: the object is there, with its lists, and nothing is reported
  const config = configGet(dir);
  const docPage = config.docPageList[0];
  assert.deepEqual(docPage.problemList, []);
  const decl = docPage.objectList.find((one) => one.id === id);
  assert.ok(decl, 'react-doc finds the object the core made');
  assert.equal(decl.dir, `page/.doc-page/object-frontend/${id}--Shelf of the core`);
  const merged = objectFrontendAssetListMerge([], decl.listList);
  assert.deepEqual(merged.problemList, []);
  const coreObject = coreData(dir, 'object-frontend/get', { id });
  const recordOf = ({ key, kind, itemId, name, pathList, listGroupPath }) => ({ key, kind, itemId, ...(name ? { name } : {}), ...(pathList?.length ? { pathList } : {}), listGroupPath });
  assert.deepEqual(merged.assetList.map(recordOf), coreObject.assetList.map(recordOf));
  assert.deepEqual(coreObject.assetList.map((one) => [one.key, one.partition, one.groupPath]), [['cover-dune', 'example', 'example'], ['note-1', 'example', 'example/note/deep'], ['book-1', 'real', 'real/book']]);

  // the store: every item answered the same by both
  const nodeList = (await nodeRun(dir, 'GET', 'item/list', { store: 'local' })).body.data.itemList;
  const coreList = coreData(dir, 'item/list', { store: 'local' }).itemList;
  assert.equal(nodeList.length, 4);
  assert.deepEqual(coreList, nodeList);
  for (const item of nodeList) {
    const nodeGet = (await nodeRun(dir, 'GET', 'item/get', { store: 'local', itemId: item.itemId })).body;
    assert.deepEqual(coreRun(dir, 'item/get', { store: 'local', itemId: item.itemId }), { code: 0, data: nodeGet.data });
  }
  assert.equal(nodeList.find((one) => one.itemId === cover.itemId).folder, `~page:docs/.doc-page/object-frontend/${id}--Shelf of the core/item`);
  const nodeBytes = (await nodeRun(dir, 'GET', 'item/data', { store: 'local', itemId: cover.itemId })).body;
  assert.deepEqual(nodeBytes, PNG);
  assert.deepEqual(Buffer.from(coreData(dir, 'item/data', { store: 'local', itemId: cover.itemId }).dataBase64, 'base64'), PNG);
  const nodeAlias = (await nodeRun(dir, 'GET', 'item/get', { store: 'local', itemId: book.itemId, versionId: 'as bought' })).body.data.version;
  assert.equal(nodeAlias.text, 'title: Dune\nyear: 1965\n');

  // the entry as react-doc parses it
  const entryItem = nodeList.find((one) => one.owner?.role === 'entry');
  const entryText = (await nodeRun(dir, 'GET', 'item/get', { store: 'local', itemId: entryItem.itemId })).body.data.version.text;
  const { entry, problemList } = objectFrontendEntryParse(entryText);
  assert.deepEqual(problemList, []);
  assert.deepEqual(entry, { name: 'Shelf of the core', type: 'demo.shelf', description: 'made by the core', assetList: [], metadata: { order: ['a', 'b'], note: 'a: b' } });

  // react-doc writes on into the object of the core, and the core reads what it wrote
  const added = (await nodeRun(dir, 'POST', 'object-frontend/asset/create', { id, kind: 'book', name: 'Emma', pathList: ['/book/classic/emma'], text: 'title: Emma\n' })).body;
  assert.equal(added.code, 0, added.message);
  assert.equal(added.data.key, 'book-2');
  const head = (await nodeRun(dir, 'GET', 'item/get', { store: 'local', itemId: note.itemId })).body.data.version;
  const updated = (await nodeRun(dir, 'POST', 'item/update', { store: 'local', itemId: note.itemId, hashBase: head.hash, text: '# changed by the page\n' })).body;
  assert.equal(updated.code, 0, updated.message);
  assert.equal(updated.data.item.versionList.length, 2, 'the save mode the core set is the item\'s');
  const renamed = (await nodeRun(dir, 'POST', 'object-frontend/meta/set', { id, name: 'Shelf renamed' })).body;
  assert.equal(renamed.code, 0, renamed.message);
  const coreAfter = coreData(dir, 'object-frontend/get', { id });
  assert.equal(coreAfter.object.name, 'Shelf renamed');
  assert.ok(coreAfter.object.dir.endsWith(`${id}--Shelf renamed`));
  assert.deepEqual(coreAfter.assetList.map((one) => one.key), ['cover-dune', 'note-1', 'book-1', 'book-2']);
  assert.deepEqual(coreAfter.problemList, []);
  assert.equal(coreData(dir, 'object-frontend/asset/read', { id, key: 'book-2' }).version.text, 'title: Emma\n');
  assert.equal(coreData(dir, 'object-frontend/asset/read', { id, key: 'note-1' }).version.text, '# changed by the page\n');
  assert.deepEqual(coreData(dir, 'item/list', { store: 'local' }).itemList, (await nodeRun(dir, 'GET', 'item/list', { store: 'local' })).body.data.itemList);
  fs.rmSync(dir, { recursive: true, force: true });
});

// ---------- one sequence, two backends ----------

// ids and times aside: every id becomes ID{n} in the order it first appears, every time TIME
function normalizerCreate() {
  const idList = [];
  const normalize = (value) => {
    let text = JSON.stringify(value);
    for (const match of text.matchAll(/\b[w-z](?=[0-9a-z]*\d)[0-9a-z]{10}\b/g)) if (!idList.includes(match[0])) idList.push(match[0]);
    idList.forEach((id, index) => { text = text.split(id).join(`ID${index}`); });
    return JSON.parse(text.replace(/\b\d{8}_\d{8}[+-]\d{2}\b/g, 'TIME'));
  };
  return normalize;
}

// what a doc page folder holds, as data: the yaml files parsed, the other files as text or base64
function treeRead(coreDir, dirAbs, normalize) {
  const out = {};
  const visit = (rel) => {
    for (const one of fs.readdirSync(path.join(dirAbs, rel), { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const relOne = rel ? `${rel}/${one.name}` : one.name;
      if (one.isDirectory()) {
        visit(relOne);
        continue;
      }
      const bytes = fs.readFileSync(path.join(dirAbs, relOne));
      out[relOne] = one.name.endsWith('.yaml') || one.name.endsWith('.yaml.bak')
        ? coreRunYaml(bytes.toString('utf-8'))
        : (bytes.includes(0) ? `base64:${bytes.toString('base64')}` : bytes.toString('utf-8'));
    }
  };
  visit('');
  // the files in an order that does not depend on the ids
  const normalized = normalize(out);
  return Object.fromEntries(Object.entries(normalized).sort(([a], [b]) => a.localeCompare(b)));
}
const { parse: yamlParse } = await import('yaml');
const coreRunYaml = (text) => yamlParse(text);

test('one sequence of requests: react-doc\'s middleware and the core answer the same, and leave the same files', async () => {
  const dirNode = fixtureCreate();
  const dirCore = fixtureCreate();
  const normalizeNode = normalizerCreate();
  const normalizeCore = normalizerCreate();
  const said = { node: {}, core: {} };
  // one step on both sides: the request built from what each side answered before
  const step = async (name, method, route, argsOf, { keep } = {}) => {
    const nodeAnswer = (await nodeRun(dirNode, method, route, argsOf(said.node))).body;
    const coreAnswer = coreRun(dirCore, route, argsOf(said.core));
    // the declarations of the whole page come with every answer of the object layer of the page: not answered by the core
    if (nodeAnswer.data && typeof nodeAnswer.data === 'object') delete nodeAnswer.data.config;
    const nodeShape = { code: nodeAnswer.code, data: nodeAnswer.data ?? null, message: nodeAnswer.message ?? '' };
    const coreShape = { code: coreAnswer.code, data: coreAnswer.data ?? null, message: coreAnswer.message ?? '' };
    assert.deepEqual(normalizeCore(coreShape), normalizeNode(nodeShape), name);
    if (keep) {
      keep(said.node, nodeAnswer.data);
      keep(said.core, coreAnswer.data);
    }
    return nodeAnswer;
  };
  const local = { store: 'local' };

  await step('an object made', 'POST', 'object-frontend/create', () => ({ docPageAlias: 'page', typeId: 'demo.shelf', name: 'Shelf', description: 'the books' }), { keep: (s, data) => { s.id = data.id; s.entry = data.itemList[0].itemId; } });
  await step('a type no doc page declares', 'POST', 'object-frontend/create', () => ({ docPageAlias: 'page', typeId: 'demo.nope', name: 'x' }));
  await step('a book', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'book', name: 'Dune', pathList: ['book//sci-fi/dune'], text: 'title: Dune\n' }), { keep: (s, data) => { s.book = data.itemId; } });
  await step('bytes said to be yaml', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'cover', dataBase64: PNG.toString('base64'), contentType: 'image/png', fileExt: 'png' }));
  await step('a cover: bytes', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'cover', key: 'cover-dune', partition: 'example', lang: '', dataBase64: PNG.toString('base64'), contentType: 'image/png', fileExt: 'png' }), { keep: (s, data) => { s.cover = data.itemId; } });
  await step('a text where a file is held', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'cover', lang: 'md', text: 'x' }));
  await step('bytes where data is held', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'book', lang: '', dataBase64: PNG.toString('base64') }));
  await step('a note that is no md', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'note', lang: 'txt', text: 'x' }));
  await step('a note in a group of its own', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'note', lang: 'md', groupPath: 'note/2026', text: '# note\n', saveMode: 'newVersion' }), { keep: (s, data) => { s.note = data.itemId; } });
  await step('a kind the type does not hold', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'film', text: 'a: 1\n' }));
  await step('no kind said', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, text: 'a: 1\n' }));
  await step('a key taken', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'book', key: 'book-1', text: 'a: 1\n' }));
  await step('a partition the type does not declare', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'book', partition: 'other', text: 'a: 1\n' }));
  await step('a path taken', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'book', pathList: ['/book/sci-fi/dune'], text: 'a: 1\n' }));
  await step('a path outside its kind', 'POST', 'object-frontend/asset/create', (s) => ({ id: s.id, kind: 'book', pathList: ['/film/dune'], text: 'a: 1\n' }));
  await step('an object nobody has', 'POST', 'object-frontend/asset/create', () => ({ id: 'w5j7ozoijz0', kind: 'book', text: 'a: 1\n' }));

  await step('read: the book', 'GET', 'item/get', (s) => ({ ...local, itemId: s.book }), { keep: (s, data) => { s.bookHash = data.version.hash; s.bookVersion = data.version.versionId; } });
  await step('read: no store', 'GET', 'item/get', (s) => ({ itemId: s.book }));
  await step('read: another store', 'GET', 'item/get', (s) => ({ store: 'cloud', itemId: s.book }));
  await step('read: no such item', 'GET', 'item/get', () => ({ ...local, itemId: 'w5j7ozoijz1' }));
  await step('read: not an id', 'GET', 'item/get', () => ({ ...local, itemId: 'Not-An-Id' }));
  await step('read: several', 'POST', 'item/get/list', (s) => ({ ...local, requestList: [{ itemId: s.cover }, { itemId: 'w5j7ozoijz1' }, { itemId: s.note, versionId: 'head' }] }));
  await step('update in place', 'POST', 'item/update', (s) => ({ ...local, itemId: s.book, hashBase: s.bookHash, text: 'title: Dune\nyear: 1965\n' }), { keep: (s, data) => { s.bookHash = data.version.hash; } });
  await step('update on a head that changed', 'POST', 'item/update', (s) => ({ ...local, itemId: s.book, hashBase: 'stale', text: 'x: 1\n' }));
  await step('update without data', 'POST', 'item/update', (s) => ({ ...local, itemId: s.book, hashBase: s.bookHash }));
  await step('a new version', 'POST', 'item/update', (s) => ({ ...local, itemId: s.book, hashBase: s.bookHash, text: 'title: Dune\nyear: 1965\nread: true\n', mode: 'newVersion', note: 'read it', versionMetadata: { reader: 'me' } }), { keep: (s, data) => { s.bookVersion2 = data.version.versionId; } });
  await step('the note saves as a new version by its own mode', 'POST', 'item/update', (s) => ({ ...local, itemId: s.note, hashBase: '4c0ae58f7b6ed59a4b1a4b0c1d0f0f5f9d1c5a1e', text: '# note 2\n' }));
  await step('an alias', 'POST', 'version/alias/set', (s) => ({ ...local, itemId: s.book, versionId: s.bookVersion, alias: ' as bought ' }));
  await step('an alias that is head', 'POST', 'version/alias/set', (s) => ({ ...local, itemId: s.book, versionId: s.bookVersion, alias: 'head' }));
  await step('an alias taken', 'POST', 'version/alias/set', (s) => ({ ...local, itemId: s.book, versionId: 'head', alias: 'as bought' }));
  await step('read by alias', 'GET', 'item/get', (s) => ({ ...local, itemId: s.book, versionId: 'as bought' }));
  await step('a version locked', 'POST', 'version/lock/set', (s) => ({ ...local, itemId: s.book, versionId: 'as bought', isLocked: true }));
  await step('a locked version is not deleted', 'POST', 'version/delete', (s) => ({ ...local, itemId: s.book, versionId: 'as bought' }));
  await step('the head is not deleted', 'POST', 'version/delete', (s) => ({ ...local, itemId: s.book, versionId: 'head' }));
  await step('checkout', 'POST', 'version/checkout', (s) => ({ ...local, itemId: s.book, versionId: 'as bought' }));
  await step('in place on a locked head', 'POST', 'item/update', (s) => ({ ...local, itemId: s.book, hashBase: 'x', text: 'x: 1\n', mode: 'inPlace' }));
  await step('unlocked', 'POST', 'version/lock/set', (s) => ({ ...local, itemId: s.book, versionId: 'as bought', isLocked: false }));
  await step('the later version deleted', 'POST', 'version/delete', (s) => ({ ...local, itemId: s.book, versionId: s.bookVersion2 }));
  await step('the only version is not deleted', 'POST', 'version/delete', (s) => ({ ...local, itemId: s.cover, versionId: 'nope' }));
  await step('dependencies set', 'POST', 'dependency/set', (s) => ({ ...local, itemId: s.book, versionId: 'head', dependencyList: [{ type: 'asset', itemId: s.cover }, { type: 'asset', itemId: s.cover, versionId: 'head' }, { type: 'source', path: '~page:docs/a.md' }] }));
  await step('a dependency added', 'POST', 'dependency/add', (s) => ({ ...local, itemId: s.note, versionId: 'head', dependency: { type: 'asset', itemId: s.book } }));
  await step('a dependency added twice', 'POST', 'dependency/add', (s) => ({ ...local, itemId: s.note, versionId: 'head', dependency: { type: 'asset', itemId: s.book, versionId: 'head' } }));
  await step('a dependency removed', 'POST', 'dependency/remove', (s) => ({ ...local, itemId: s.book, versionId: 'head', dependency: { type: 'source', path: '~page:docs/a.md' } }));
  await step('a dependency it has not removed', 'POST', 'dependency/remove', (s) => ({ ...local, itemId: s.book, versionId: 'head', dependency: { type: 'source', path: '~page:docs/b.md' } }));
  await step('dependencies read', 'GET', 'dependency/list', (s) => ({ ...local, itemId: s.book }));
  await step('dependents read', 'GET', 'dependent/list', (s) => ({ ...local, itemId: s.cover }));
  await step('a dependency that is none', 'POST', 'dependency/set', (s) => ({ ...local, itemId: s.book, versionId: 'head', dependencyList: [{ type: 'file' }] }));
  await step('version metadata', 'POST', 'version/metadata/set', (s) => ({ ...local, itemId: s.cover, versionId: 'head', versionMetadata: { width: 3, height: 3 } }));
  await step('item meta', 'POST', 'item/meta/set', (s) => ({ ...local, itemId: s.cover, contentType: 'image/x-png', saveMode: 'newVersion', manager: { ref: `asset:local/${s.book}`, role: 'file' } }));
  await step('a manager chain turning back', 'POST', 'item/meta/set', (s) => ({ ...local, itemId: s.book, manager: { ref: `asset:local/${s.cover}` } }));
  await step('item meta: keys removed', 'POST', 'item/meta/set', (s) => ({ ...local, itemId: s.cover, saveMode: null, manager: null }));
  await step('an item locked', 'POST', 'item/lock/set', (s) => ({ ...local, itemId: s.cover, isLocked: true }));
  await step('a locked item is not deleted', 'POST', 'item/delete', (s) => ({ ...local, itemId: s.cover }));
  await step('an item unlocked', 'POST', 'item/lock/set', (s) => ({ ...local, itemId: s.cover, isLocked: false }));
  await step('a move inside a folder an object owns is the object\'s', 'POST', 'item/move', (s) => ({ ...local, itemId: s.cover, groupPath: 'real' }));

  await step('the record: a name and paths', 'POST', 'object-frontend/asset/meta/set', (s) => ({ id: s.id, key: 'book-1', name: 'Dune (1965)', pathList: ['/book/sci-fi/dune', '/author/frank-herbert/dune'] }));
  await step('the record: no such key', 'POST', 'object-frontend/asset/meta/set', (s) => ({ id: s.id, key: 'nope', name: 'x' }));
  await step('moved to another partition', 'POST', 'object-frontend/asset/move', (s) => ({ id: s.id, key: 'book-1', groupPath: 'example/book' }));
  await step('a partition made', 'POST', 'object-frontend/partition/create', (s) => ({ id: s.id, partition: 'real' }));
  await step('a partition made twice', 'POST', 'object-frontend/partition/create', (s) => ({ id: s.id, partition: 'real' }));
  await step('a partition the type does not declare', 'POST', 'object-frontend/partition/create', (s) => ({ id: s.id, partition: 'other' }));
  await step('the object: its name and metadata', 'POST', 'object-frontend/meta/set', (s) => ({ id: s.id, name: 'Shelf of books', metadata: { shown: true } }));
  await step('an asset removed', 'POST', 'object-frontend/asset/remove', (s) => ({ id: s.id, key: 'cover-dune' }));
  await step('an asset removed twice', 'POST', 'object-frontend/asset/remove', (s) => ({ id: s.id, key: 'cover-dune' }));
  await step('a deleted item is not attached', 'POST', 'object-frontend/asset/attach', (s) => ({ id: s.id, itemId: s.cover, kind: 'cover', key: 'cover-dune' }));
  await step('restored', 'POST', 'item/restore', (s) => ({ ...local, itemId: s.cover }));
  await step('attached again', 'POST', 'object-frontend/asset/attach', (s) => ({ id: s.id, itemId: s.cover, kind: 'cover', key: 'cover-dune' }));
  await step('a partition deleted', 'POST', 'object-frontend/partition/delete', (s) => ({ id: s.id, partition: 'real' }));
  await step('every item, at the end', 'GET', 'item/list', () => local);
  await step('the object deleted', 'POST', 'object-frontend/delete', (s) => ({ id: s.id }));
  await step('every item, deleted', 'GET', 'item/list', () => local);

  // the same files on both sides
  const treeNode = treeRead(dirCore, path.join(dirNode, 'page', '.doc-page'), normalizerCreate());
  const treeCore = treeRead(dirCore, path.join(dirCore, 'page', '.doc-page'), normalizerCreate());
  assert.deepEqual(Object.keys(treeCore), Object.keys(treeNode));
  assert.deepEqual(treeCore, treeNode);
  fs.rmSync(dirNode, { recursive: true, force: true });
  fs.rmSync(dirCore, { recursive: true, force: true });
});

test('the http server of the core answers the routes as the middleware does', async () => {
  const dir = fixtureCreate();
  const port = 45420 + Math.floor(Math.random() * 30) + 1;
  const server = spawn(coreBin, ['serve', '--page', path.join(dir, 'page'), '--port', String(port)], { stdio: ['ignore', 'pipe', 'inherit'] });
  try {
    await new Promise((resolve, reject) => {
      server.stdout.once('data', resolve);
      server.once('exit', (code) => reject(new Error(`the server ended (${code})`)));
    });
    const http = async (method, route, args) => {
      const url = `http://127.0.0.1:${port}/__doc-asset/${route}${method === 'GET' ? queryOf(args) : ''}`;
      const response = await fetch(url, method === 'POST' ? { method, body: JSON.stringify(args ?? {}) } : undefined);
      const isJson = (response.headers.get('content-type') ?? '').startsWith('application/json');
      return { status: response.status, type: response.headers.get('content-type'), body: isJson ? await response.json() : Buffer.from(await response.arrayBuffer()) };
    };
    const created = await http('POST', 'object-frontend/create', { typeId: 'demo.shelf', name: 'Over http' });
    assert.equal(created.status, 200);
    const { id } = created.body.data;
    const cover = await http('POST', 'object-frontend/asset/create', { id, kind: 'cover', lang: '', dataBase64: PNG.toString('base64'), contentType: 'image/png', fileExt: 'png' });
    const note = await http('POST', 'object-frontend/asset/create', { id, kind: 'note', lang: 'md', text: '# over http: 100% & more\n', name: 'a note' });
    assert.equal(note.body.code, 0, note.body.message);
    // the same folder read by both: the same status and the same body, route by route
    const requestList = [
      ['GET', 'item/list', { store: 'local' }],
      ['GET', 'item/get', { store: 'local', itemId: note.body.data.itemId }],
      ['GET', 'item/get', { store: 'local', itemId: 'w5j7ozoijz1' }],
      ['GET', 'item/get', { itemId: note.body.data.itemId }],
      ['GET', 'item/get', { store: 'cloud', itemId: note.body.data.itemId }],
      ['GET', 'dependency/list', { store: 'local', itemId: note.body.data.itemId }],
      ['GET', 'item/nope', { store: 'local' }],
      ['POST', 'item/nope', { store: 'local' }],
      ['POST', 'object-frontend/nope', {}],
      ['POST', 'object-frontend/asset/create', { id, kind: 'film', text: 'a: 1\n' }],
      ['POST', 'object-frontend/asset/meta/set', { id, key: 'nope', name: 'x' }],
      ['POST', 'item/update', { store: 'local', itemId: note.body.data.itemId, hashBase: 'stale', text: 'x' }],
    ];
    for (const [method, route, args] of requestList) {
      const ours = await http(method, route, args);
      const theirs = await nodeRun(dir, method, route, args);
      assert.deepEqual({ status: ours.status, body: ours.body }, { status: theirs.status, body: theirs.body }, `${method} ${route} ${JSON.stringify(args)}`);
    }
    const data = await http('GET', 'item/data', { store: 'local', itemId: cover.body.data.itemId });
    assert.deepEqual([data.status, data.type, data.body], [200, 'image/png', PNG]);
    assert.equal((await fetch(`http://127.0.0.1:${port}/elsewhere`)).status, 404);
  } finally {
    server.kill();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
