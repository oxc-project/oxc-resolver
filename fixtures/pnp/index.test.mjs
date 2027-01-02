import { test } from 'node:test'
import assert from 'node:assert'
import pnpapi from 'pnpapi'

import { ResolverFactory } from '../../napi/index.js'

test('resolver', () => {
  const resolver = new ResolverFactory()
  const directory = import.meta.dirname
  const resolution = resolver.sync(directory, 'is-even')
  assert.strictEqual(resolution.path, pnpapi.resolveRequest('is-even', directory))
})

test('npm alias with exports', () => {
  const resolver = new ResolverFactory({ conditionNames: ['node', 'require'] })
  const directory = import.meta.dirname
  for (const specifier of ['aliased-pathe', 'aliased-pathe/utils']) {
    const resolution = resolver.sync(directory, specifier)
    assert.strictEqual(resolution.path, pnpapi.resolveRequest(specifier, directory))
  }
})

test('linked package with exports and another name', () => {
  const resolver = new ResolverFactory({ conditionNames: ['node', 'require'] })
  const directory = import.meta.dirname
  for (const specifier of [
    'linked-exports/valid',
    'linked-exports//valid',
    'linked-exports/./valid',
    'linked-exports/valid/.',
    'linked-exports/x/../valid',
    'linked-exports/../linked-exports/valid',
    'linked-exports/../shared/lib.js',
    'linked-exports/entry',
    'aliased-pathe/',
    'preact//devtools',
    'preact/',
    'linked-same-name/x/file',
    'linked-same-name/../linked-exports/valid',
    'linked-same-name/../shared/lib.js',
    'outer/feature',
    'outer/inner/feature',
    'portal-outer/inner/feature',
  ]) {
    const resolution = resolver.sync(directory, specifier)
    assert.strictEqual(resolution.path, pnpapi.resolveRequest(specifier, directory), specifier)
  }

  // An export that matches is final, even though a file is named like the subpath.
  // A package installed under its own name does not fall back to files either.
  for (const specifier of [
    'linked-exports/missing',
    'linked-exports/invalid',
    'linked-exports/entry-file',
    'linked-same-name/unexported',
    'linked-same-name/x/../unexported',
    'linked-same-name/../linked-exports/missing',
    'linked-same-name/../linked-exports/main.js',
    'lib/../linked-exports/main.js',
    'lib/../linked-same-name/unexported',
    'outer/inner/unexported',
  ]) {
    assert.throws(() => pnpapi.resolveRequest(specifier, directory))
    const resolution = resolver.sync(directory, specifier)
    assert.ok(resolution.error)
    assert.strictEqual(resolution.path, undefined)
  }
})
