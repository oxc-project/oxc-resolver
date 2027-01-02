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
  const valid = resolver.sync(directory, 'linked-exports/valid')
  assert.strictEqual(valid.path, pnpapi.resolveRequest('linked-exports/valid', directory))

  // An export that matches is final, even though a file is named like the subpath
  for (const subpath of ['missing', 'invalid']) {
    const specifier = `linked-exports/${subpath}`
    assert.throws(() => pnpapi.resolveRequest(specifier, directory))
    const resolution = resolver.sync(directory, specifier)
    assert.ok(resolution.error)
    assert.strictEqual(resolution.path, undefined)
  }
})
