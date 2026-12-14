#!/usr/bin/env node
// Runs the parity tests: the core held against react-doc's own plugin code (parity.test.mjs).
// Needs the checkout of react-doc this core is aligned to (REACT_DOC_DIR, else the folder
// react-doc beside the folder holding this repository) with its dependencies installed, and
// builds the command line of the core first (cargo build --features server).
//
//   node tests/parity/parity-run.mjs
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const reactDocDir = [process.env.REACT_DOC_DIR, path.resolve(repoDir, '..', '..', 'react-doc')]
  .filter(Boolean).find((dir) => fs.existsSync(path.join(dir, 'main', 'frontend', 'plugin', 'doc-asset-store.ts')));
if (!reactDocDir) {
  console.error('no checkout of react-doc: set REACT_DOC_DIR to its folder');
  process.exit(2);
}
const frontendDir = path.join(reactDocDir, 'main', 'frontend');
const cargoEnv = { ...process.env, PATH: `${path.join(os.homedir(), '.cargo', 'bin')}${path.delimiter}${process.env.PATH}` };
const build = spawnSync('cargo', ['build', '--features', 'server', '--bin', 'react-doc-core'], { cwd: repoDir, stdio: 'inherit', env: cargoEnv });
if (build.status !== 0) process.exit(build.status ?? 1);
const run = spawnSync(process.execPath, [
  '--import', 'tsx', '--import', path.join(frontendDir, 'src', 'lib', 'node-test-register.js'),
  '--test', path.join(repoDir, 'tests', 'parity', 'parity.test.mjs'),
], {
  // tsx and the libraries of the plugin code are those of react-doc
  cwd: frontendDir,
  stdio: 'inherit',
  env: { ...process.env, REACT_DOC_DIR: reactDocDir, REACT_DOC_CORE_BIN: path.join(repoDir, 'target', 'debug', 'react-doc-core') },
});
process.exit(run.status ?? 1);
