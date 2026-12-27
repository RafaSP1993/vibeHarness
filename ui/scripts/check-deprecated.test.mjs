import assert from 'node:assert/strict';
import { test } from 'node:test';

import { check, packagesOf } from './check-deprecated.mjs';

const lock = {
  packages: {
    '': { name: 'app', version: '1.0.0' },
    'node_modules/good': { version: '1.0.0' },
    'node_modules/@scope/old': { version: '2.0.0' },
    'node_modules/good/node_modules/@scope/old': { version: '2.0.0' },
    'node_modules/alias': { name: 'real', version: '3.0.0' },
  },
};
const registry = (messages) => async (name, version) => messages[`${name}@${version}`];

test('lists each package and version once, without the app itself', () => {
  assert.deepEqual(packagesOf(lock), [
    { name: 'good', version: '1.0.0' },
    { name: '@scope/old', version: '2.0.0' },
    { name: 'real', version: '3.0.0' },
  ]);
});

test('accepts a lockfile without deprecated packages', async () => {
  assert.deepEqual(await check(lock, {}, registry({})), []);
});

test('names a package that was deprecated after it was locked', async () => {
  assert.deepEqual(await check(lock, {}, registry({ '@scope/old@2.0.0': 'use new' })), [
    '@scope/old@2.0.0 is deprecated: use new',
  ]);
});

test('accepts an exception', async () => {
  const problems = await check(lock, { real: 'reason' }, registry({ 'real@3.0.0': 'use new' }));
  assert.deepEqual(problems, []);
});

test('does not take an inherited name for an exception', async () => {
  const other = { packages: { 'node_modules/constructor': { version: '1.0.0' } } };
  assert.deepEqual(await check(other, {}, registry({ 'constructor@1.0.0': 'use new' })), [
    'constructor@1.0.0 is deprecated: use new',
  ]);
});

test('rejects an exception that is no longer needed', async () => {
  assert.deepEqual(await check(lock, { real: 'reason' }, registry({})), [
    'real is no longer deprecated or used: remove its exception',
  ]);
});

test('fails when the registry cannot answer', async () => {
  const down = async () => {
    throw new Error('registry down');
  };
  await assert.rejects(check(lock, {}, down), /registry down/);
});
