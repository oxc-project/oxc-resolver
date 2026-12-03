# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [12.0.0](https://github.com/oxc-project/oxc-resolver/compare/v11.24.3...v12.0.0) - 2026-12-03

### <!-- 0 -->🚀 Features

- *(napi)* accept `RegExp` and path strings in `restrictions` ([#1509](https://github.com/oxc-project/oxc-resolver/pull/1509)) (by @Boshen)
- *(tsconfig)* apply `customConditions` and `moduleSuffixes` ([#1499](https://github.com/oxc-project/oxc-resolver/pull/1499)) (by @Boshen)
- *(tsconfig)* discover `jsconfig.json` ([#1497](https://github.com/oxc-project/oxc-resolver/pull/1497)) (by @Boshen)
- *(dts)* [**breaking**] default `typesVersions` to `Latest` and remove `TypesVersions::First` ([#1445](https://github.com/oxc-project/oxc-resolver/pull/1445)) (by @sxzzbot)
- *(dts)* add `typesVersions` option to select entries by TypeScript version ([#1422](https://github.com/oxc-project/oxc-resolver/pull/1422)) (by @sxzzbot)
- *(napi)* expose findTsconfig methods in Node API ([#1403](https://github.com/oxc-project/oxc-resolver/pull/1403)) (by @sapphi-red)
- support Node.js package maps ([#1331](https://github.com/oxc-project/oxc-resolver/pull/1331)) (by @Boshen)

### <!-- 1 -->🐛 Bug Fixes

- *(tsconfig)* apply `rootDirs` to an importer below a symlinked directory ([#1502](https://github.com/oxc-project/oxc-resolver/pull/1502)) (by @Boshen)
- *(tsconfig)* do not inherit what a tsconfig sets to `null` ([#1498](https://github.com/oxc-project/oxc-resolver/pull/1498)) (by @Boshen)
- *(tsconfig)* match `include` and `exclude` the way TypeScript does ([#1496](https://github.com/oxc-project/oxc-resolver/pull/1496)) (by @Boshen)
- *(tsconfig)* give a file no tsconfig lists the nearest tsconfig ([#1495](https://github.com/oxc-project/oxc-resolver/pull/1495)) (by @Boshen)
- *(tsconfig)* follow project references as a graph ([#1494](https://github.com/oxc-project/oxc-resolver/pull/1494)) (by @Boshen)
- *(tsconfig)* find an `extends` package config the way TypeScript does ([#1493](https://github.com/oxc-project/oxc-resolver/pull/1493)) (by @Boshen)
- *(tsconfig)* keep a tsconfig when what it extends or references cannot be loaded ([#1492](https://github.com/oxc-project/oxc-resolver/pull/1492)) (by @Boshen)
- *(dts)* resolve `exports` and `imports` like TypeScript ([#1487](https://github.com/oxc-project/oxc-resolver/pull/1487)) (by @Boshen)
- expand 8.3 short names in symlink targets on Windows ([#1483](https://github.com/oxc-project/oxc-resolver/pull/1483)) (by @shulaoda)
- *(tsconfig)* preserve inherited file pattern anchors ([#1358](https://github.com/oxc-project/oxc-resolver/pull/1358)) (by @camc314)
- align subpath imports containing `?` and `#` with Vite ([#1443](https://github.com/oxc-project/oxc-resolver/pull/1443)) (by @Boshen)
- honor Node's package-map CLI option ([#1441](https://github.com/oxc-project/oxc-resolver/pull/1441)) (by @Boshen)
- *(tsconfig)* resolve dot-prefixed path aliases ([#1388](https://github.com/oxc-project/oxc-resolver/pull/1388)) (by @Boshen)
- *(bench)* stabilize CodSpeed workloads ([#1435](https://github.com/oxc-project/oxc-resolver/pull/1435)) (by @Boshen)
- *(cache)* keep links to unsupported DOS device paths instead of failing ([#1428](https://github.com/oxc-project/oxc-resolver/pull/1428)) (by @shulaoda)
- *(tsconfig)* do not let a reference without paths shadow the parent ([#1424](https://github.com/oxc-project/oxc-resolver/pull/1424)) (by @JounQin)
- isolate tsconfig caches across resolver clones ([#1402](https://github.com/oxc-project/oxc-resolver/pull/1402)) (by @sapphi-red)
- reject invalid IPv6 file URL hosts ([#1434](https://github.com/oxc-project/oxc-resolver/pull/1434)) (by @Boshen)
- preserve unicode in escaped fragment paths ([#1433](https://github.com/oxc-project/oxc-resolver/pull/1433)) (by @Boshen)
- *(dts)* try the `.json` file itself after `.d.json.ts` for json imports ([#1377](https://github.com/oxc-project/oxc-resolver/pull/1377)) (by @ocavue)

### <!-- 2 -->🚜 Refactor

- classify exports keys once in package_exports_resolve ([#1486](https://github.com/oxc-project/oxc-resolver/pull/1486)) (by @Boshen)
- *(tsconfig)* share ${configDir} handling ([#1460](https://github.com/oxc-project/oxc-resolver/pull/1460)) (by @Boshen)
- merge the two bare-package loaders ([#1455](https://github.com/oxc-project/oxc-resolver/pull/1455)) (by @Boshen)
- fold the repeated exports-field loops ([#1454](https://github.com/oxc-project/oxc-resolver/pull/1454)) (by @Boshen)
- share the percent-encoded separator and drive-letter checks ([#1449](https://github.com/oxc-project/oxc-resolver/pull/1449)) (by @Boshen)
- *(napi)* share the alias and fallback conversion ([#1450](https://github.com/oxc-project/oxc-resolver/pull/1450)) (by @Boshen)

### <!-- 3 -->📚 Documentation

- *(tsconfig)* describe tsconfig handling and its differences from TypeScript ([#1500](https://github.com/oxc-project/oxc-resolver/pull/1500)) (by @Boshen)
- fix stale comments ([#1447](https://github.com/oxc-project/oxc-resolver/pull/1447)) (by @Boshen)

### <!-- 4 -->⚡ Performance

- *(cache)* track only the links being followed when detecting circular symlinks ([#1504](https://github.com/oxc-project/oxc-resolver/pull/1504)) (by @Boshen)
- find the `package.json` of a package without reading the directories below it ([#1503](https://github.com/oxc-project/oxc-resolver/pull/1503)) (by @Boshen)
- *(tsconfig)* share inherited `paths` between tsconfigs ([#1489](https://github.com/oxc-project/oxc-resolver/pull/1489)) (by @Boshen)
- *(cache)* drop the canonical path copy from every cache entry ([#1488](https://github.com/oxc-project/oxc-resolver/pull/1488)) (by @Boshen)
- *(cache)* skip `strip_prefix` when canonicalizing below a symlink ([#1470](https://github.com/oxc-project/oxc-resolver/pull/1470)) (by @Boshen)
- *(tsconfig)* index wildcard path prefixes ([#1430](https://github.com/oxc-project/oxc-resolver/pull/1430)) (by @Dunqing)
- enable Wasm 128bit SIMD Extension ([#1400](https://github.com/oxc-project/oxc-resolver/pull/1400)) (by @sapphi-red)

### <!-- 6 -->🧪 Testing

- *(tsconfig)* list an unparsable `extends` target in `extended_paths` ([#1506](https://github.com/oxc-project/oxc-resolver/pull/1506)) (by @Boshen)
- *(tsconfig)* add a conformance harness against TypeScript ([#1491](https://github.com/oxc-project/oxc-resolver/pull/1491)) (by @Boshen)

### Contributors

* @Boshen
* @shulaoda
* @renovate[bot]
* @camc314
* @sxzzbot
* @Dunqing
* @sapphi-red
* @JounQin
* @ocavue

## [11.24.3](https://github.com/oxc-project/oxc-resolver/compare/v11.24.2...v11.24.3) - 2026-08-24

### <!-- 2 -->🚜 Refactor

- normalize fixture directory names ([#1329](https://github.com/oxc-project/oxc-resolver/pull/1329)) (by @Boshen)

### <!-- 3 -->📚 Documentation

- update sponsor section ([#1311](https://github.com/oxc-project/oxc-resolver/pull/1311)) (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]
* @20jasper

## [11.24.2](https://github.com/oxc-project/oxc-resolver/compare/v11.24.1...v11.24.2) - 2026-07-12

### <!-- 5 -->🎨 Styling

- group and merge imports ([#1299](https://github.com/oxc-project/oxc-resolver/pull/1299)) (by @Boshen)

### Contributors

* @renovate[bot]
* @Boshen

## [11.24.0](https://github.com/oxc-project/oxc-resolver/compare/v11.23.0...v11.24.0) - 2026-07-12

### <!-- 0 -->🚀 Features

- expose tsconfig paths resolve method without file existence check ([#1282](https://github.com/oxc-project/oxc-resolver/pull/1282)) (by @sapphi-red)
- add `ResolveError::TsconfigLoadFailed` for tsconfig read and parse failures ([#1287](https://github.com/oxc-project/oxc-resolver/pull/1287)) (by @shulaoda)

### <!-- 2 -->🚜 Refactor

- replace cfg-if dependency with std cfg_select! macro ([#1290](https://github.com/oxc-project/oxc-resolver/pull/1290)) (by @Boshen)

### <!-- 3 -->📚 Documentation

- normalize README sponsor section ([#1273](https://github.com/oxc-project/oxc-resolver/pull/1273)) (by @Boshen)

### <!-- 4 -->⚡ Performance

- *(cache)* reuse the child path when its parent canonicalizes to itself ([#1288](https://github.com/oxc-project/oxc-resolver/pull/1288)) (by @Boshen)
- *(napi)* shrink release binaries (path remap + build-std without backtrace) ([#1283](https://github.com/oxc-project/oxc-resolver/pull/1283)) (by @Boshen)

### Contributors

* @sapphi-red
* @Boshen
* @renovate[bot]
* @shulaoda

## [11.23.0](https://github.com/oxc-project/oxc-resolver/compare/v11.22.0...v11.23.0) - 2026-07-02

### <!-- 0 -->🚀 Features

- *(tsconfig)* expose outDir, declarationDir, resolveJsonModule, checkJs ([#1257](https://github.com/oxc-project/oxc-resolver/pull/1257)) (by @Boshen)

### <!-- 1 -->🐛 Bug Fixes

- *(exports)* propagate the last error in array target resolution ([#1267](https://github.com/oxc-project/oxc-resolver/pull/1267)) (by @Boshen)

### <!-- 2 -->🚜 Refactor

- deduplicate cross-file helpers, drop stale lint allows ([#1269](https://github.com/oxc-project/oxc-resolver/pull/1269)) (by @Boshen)
- *(dts)* deduplicate package entry selection and remove dead code ([#1266](https://github.com/oxc-project/oxc-resolver/pull/1266)) (by @Boshen)
- *(tsconfig)* skip TsConfig deep clone for non-root configs ([#1265](https://github.com/oxc-project/oxc-resolver/pull/1265)) (by @Boshen)
- *(alias)* compile fallback aliases once at construction ([#1264](https://github.com/oxc-project/oxc-resolver/pull/1264)) (by @Boshen)

### <!-- 4 -->⚡ Performance

- *(alias)* scan a packed first-byte array instead of striding over alias entries ([#1260](https://github.com/oxc-project/oxc-resolver/pull/1260)) (by @Boshen)

### Contributors

* @Boshen

## [11.22.0](https://github.com/oxc-project/oxc-resolver/compare/v11.21.3...v11.22.0) - 2026-06-30

### <!-- 0 -->🚀 Features

- *(file_system)* make FileSystemOs cheaply cloneable and Debug ([#1230](https://github.com/oxc-project/oxc-resolver/pull/1230)) (by @Boshen)

### <!-- 2 -->🚜 Refactor

- *(package-json)* dedupe simd/serde backends behind JSON traits ([#1229](https://github.com/oxc-project/oxc-resolver/pull/1229)) (by @Boshen)

### <!-- 3 -->📚 Documentation

- *(path)* trim verbose comments in normalize_with ([#1233](https://github.com/oxc-project/oxc-resolver/pull/1233)) (by @Boshen)

### <!-- 4 -->⚡ Performance

- type-erase the filesystem into a non-generic ResolverImpl core ([#1255](https://github.com/oxc-project/oxc-resolver/pull/1255)) (by @Boshen)
- reduce tsconfig paths binary size ([#1250](https://github.com/oxc-project/oxc-resolver/pull/1250)) (by @Boshen)
- avoid UTF-8 validation on alias and .d.ts resolve hot paths ([#1244](https://github.com/oxc-project/oxc-resolver/pull/1244)) (by @Boshen)
- *(alias)* skip UTF-8 validation of resolved path when no alias key matches ([#1240](https://github.com/oxc-project/oxc-resolver/pull/1240)) (by @Boshen)
- *(tsconfig)* reuse cached lstat to avoid redundant stat in get_tsconfig ([#1238](https://github.com/oxc-project/oxc-resolver/pull/1238)) (by @Boshen)
- *(resolve)* compute parent once in package.json scope walk ([#1235](https://github.com/oxc-project/oxc-resolver/pull/1235)) (by @Boshen)
- *(specifier)* SIMD fast-reject of specifiers without query/fragment ([#1234](https://github.com/oxc-project/oxc-resolver/pull/1234)) (by @Boshen)
- *(tsconfig)* cut allocations in glob ownership matching ([#1232](https://github.com/oxc-project/oxc-resolver/pull/1232)) (by @Boshen)
- *(path)* drop Chain<Once, Components> in normalize_with ([#1231](https://github.com/oxc-project/oxc-resolver/pull/1231)) (by @Boshen)
- *(browser-field)* fast-reject non-matching keys before normalize ([#1227](https://github.com/oxc-project/oxc-resolver/pull/1227)) (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]

## [11.21.3](https://github.com/oxc-project/oxc-resolver/compare/v11.21.2...v11.21.3) - 2026-06-18

### <!-- 1 -->🐛 Bug Fixes

- *(tsconfig)* only attach an auto-discovered tsconfig to a file it owns ([#1220](https://github.com/oxc-project/oxc-resolver/pull/1220)) (by @shulaoda)

### <!-- 2 -->🚜 Refactor

- outline normalize_with to reduce binary size ([#1222](https://github.com/oxc-project/oxc-resolver/pull/1222)) (by @Boshen)

### Contributors

* @Boshen
* @shulaoda

## [11.21.2](https://github.com/oxc-project/oxc-resolver/compare/v11.21.1...v11.21.2) - 2026-06-17

### <!-- 2 -->🚜 Refactor

- replace fancy-regex with regress ([#1219](https://github.com/oxc-project/oxc-resolver/pull/1219)) (by @Boshen)

### Contributors

* @Boshen

## [11.21.1](https://github.com/oxc-project/oxc-resolver/compare/v11.21.0...v11.21.1) - 2026-06-17

### <!-- 1 -->🐛 Bug Fixes

- *(tsconfig)* walk up for non-TS and `allowJs`-off `.js` importers ([#1216](https://github.com/oxc-project/oxc-resolver/pull/1216)) (by @shulaoda)
- *(tsconfig)* honor explicit non-TS extensions in `include` ([#1213](https://github.com/oxc-project/oxc-resolver/pull/1213)) (by @shulaoda)

### <!-- 2 -->🚜 Refactor

- *(cache)* replace papaya with dashmap ([#1214](https://github.com/oxc-project/oxc-resolver/pull/1214)) (by @Boshen)

### <!-- 6 -->🧪 Testing

- verify node_modules canonicalization across layouts ([#1200](https://github.com/oxc-project/oxc-resolver/pull/1200)) (by @Boshen)

### Contributors

* @shulaoda
* @Boshen

## [11.21.0](https://github.com/oxc-project/oxc-resolver/compare/v11.20.0...v11.21.0) - 2026-06-03

### <!-- 0 -->🚀 Features

- *(tsconfig)* support package.json imports field in extends ([#1199](https://github.com/oxc-project/oxc-resolver/pull/1199)) (by @Boshen)

### <!-- 1 -->🐛 Bug Fixes

- *(tsconfig)* apply each referenced project's own `allowJs` ([#1198](https://github.com/oxc-project/oxc-resolver/pull/1198)) (by @shulaoda)
- make symlink_metadata VPath-aware for Yarn PnP ([#1183](https://github.com/oxc-project/oxc-resolver/pull/1183)) (by @Boshen)

### <!-- 4 -->⚡ Performance

- borrow relative main field instead of allocating a "./" prefix ([#1187](https://github.com/oxc-project/oxc-resolver/pull/1187)) (by @Boshen)
- *(cache)* move package.json path into parse instead of cloning ([#1186](https://github.com/oxc-project/oxc-resolver/pull/1186)) (by @Boshen)
- eliminate symlink stat syscalls by reusing canonicalization ([#1184](https://github.com/oxc-project/oxc-resolver/pull/1184)) (by @Boshen)
- reduce resolution syscalls by unifying stat and lstat ([#1182](https://github.com/oxc-project/oxc-resolver/pull/1182)) (by @Boshen)

### <!-- 9 -->💼 Other

- add baselines for each package manager x node_modules layout ([#1176](https://github.com/oxc-project/oxc-resolver/pull/1176)) (by @Boshen)

### Contributors

* @shulaoda
* @Boshen
* @renovate[bot]

## [11.20.0](https://github.com/oxc-project/oxc-resolver/compare/v11.19.2...v11.20.0) - 2026-05-27

### <!-- 0 -->🚀 Features

- *(tsconfig)* parse `strict` and `strictNullChecks` compiler options ([#1166](https://github.com/oxc-project/oxc-resolver/pull/1166)) (by @kylecannon)

### <!-- 1 -->🐛 Bug Fixes

- *(tsconfig)* scope default `**/*` include to the tsconfig directory ([#1161](https://github.com/oxc-project/oxc-resolver/pull/1161)) (by @Boshen)

### Contributors

* @kylecannon
* @Boshen

## [11.19.2](https://github.com/oxc-project/oxc-resolver/compare/v11.19.1...v11.19.2) - 2026-05-25

### <!-- 1 -->🐛 Bug Fixes

- *(tsconfig)* apply later-wins semantics for extends array ([#1156](https://github.com/oxc-project/oxc-resolver/pull/1156)) (by @Boshen)
- *(tsconfig)* walk past a tsconfig that doesn't claim the file ([#1154](https://github.com/oxc-project/oxc-resolver/pull/1154)) (by @Boshen)
- *(tsconfig)* let project references take priority over their parent ([#1151](https://github.com/oxc-project/oxc-resolver/pull/1151)) (by @Boshen)
- *(tsconfig)* resolve `rootDirs` against the config that declared them ([#1150](https://github.com/oxc-project/oxc-resolver/pull/1150)) (by @Boshen)
- *(tsconfig)* resolve `baseUrl` / `paths` against the canonical tsconfig path ([#1148](https://github.com/oxc-project/oxc-resolver/pull/1148)) (by @Boshen)
- strip query fragments when calling `find_tsconfig` ([#1147](https://github.com/oxc-project/oxc-resolver/pull/1147)) (by @Boshen)
- avoid panic in resolve_file for parentless paths ([#1053](https://github.com/oxc-project/oxc-resolver/pull/1053)) (by @Boshen)
- *(dts)* strip ./ prefix from package entry when matching typesVersions ([#1051](https://github.com/oxc-project/oxc-resolver/pull/1051)) (by @Boshen)
- *(dts)* expand Declaration to TypeScript|Declaration for package entry resolution ([#1050](https://github.com/oxc-project/oxc-resolver/pull/1050)) (by @Boshen)
- *(dts)* prefer declaration extensions over JS in exports-resolved paths ([#1047](https://github.com/oxc-project/oxc-resolver/pull/1047)) (by @Boshen)
- avoid wasm/wasi dead-code lint in NodePath ([#1043](https://github.com/oxc-project/oxc-resolver/pull/1043)) (by @Boshen)
- *(napi)* replace panics with error returns to prevent WASM traps ([#1055](https://github.com/oxc-project/oxc-resolver/pull/1055)) (by @Boshen)

### <!-- 2 -->🚜 Refactor

- remove clear_cache test that dynamically creates fixtures (by @Boshen)
- move resolve and misc fixtures into fixtures/integration (by @Boshen)
- replace ignored doctest with link to example (by @Boshen)
- consolidate fixture directories for better test file mapping (by @Boshen)
- replace `url` crate with `percent-encoding` ([#1065](https://github.com/oxc-project/oxc-resolver/pull/1065)) (by @Boshen)

### <!-- 4 -->⚡ Performance

- *(cache)* pack CachedPathImpl::meta into a CachedMeta byte ([#1144](https://github.com/oxc-project/oxc-resolver/pull/1144)) (by @Boshen)
- *(cache)* store canonical path as Box<Path> instead of PathBuf ([#1143](https://github.com/oxc-project/oxc-resolver/pull/1143)) (by @Boshen)
- *(alias)* fast-reject alias entries by cached first byte ([#1142](https://github.com/oxc-project/oxc-resolver/pull/1142)) (by @Boshen)

### <!-- 6 -->🧪 Testing

- *(tsconfig)* port lookup scenarios from typescript-go ([#1155](https://github.com/oxc-project/oxc-resolver/pull/1155)) (by @Boshen)
- add 28 tests to improve coverage (92% → 93%) ([#1082](https://github.com/oxc-project/oxc-resolver/pull/1082)) (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]

## [11.19.1](https://github.com/oxc-project/oxc-resolver/compare/v11.19.0...v11.19.1) - 2026-02-28

### <!-- 1 -->🐛 Bug Fixes

- resolve normalized path on Windows even for `symlinks: false` ([#1036](https://github.com/oxc-project/oxc-resolver/pull/1036)) (by @sapphi-red)
- skip unreadable tsconfig files during auto-discovery ([#1033](https://github.com/oxc-project/oxc-resolver/pull/1033)) (by @longlho)

### <!-- 2 -->🚜 Refactor

- clean up commented-out code in parse_package_specifier ([#1035](https://github.com/oxc-project/oxc-resolver/pull/1035)) (by @Boshen)

### <!-- 4 -->⚡ Performance

- remove unnecessary String clone in PnP resolution ([#1039](https://github.com/oxc-project/oxc-resolver/pull/1039)) (by @Boshen)
- use byte operations instead of char iteration in specifier parser ([#1038](https://github.com/oxc-project/oxc-resolver/pull/1038)) (by @Boshen)

### Contributors

* @Boshen
* @sapphi-red
* @longlho

## [11.19.0](https://github.com/oxc-project/oxc-resolver/compare/v11.18.0...v11.19.0) - 2026-02-25

### <!-- 0 -->🚀 Features

- add `node_path` option to disable `NODE_PATH` env var behavior ([#1031](https://github.com/oxc-project/oxc-resolver/pull/1031)) (by @Boshen)
- add DTS resolver matching TypeScript's bundler mode ([#997](https://github.com/oxc-project/oxc-resolver/pull/997)) (by @Boshen)

### <!-- 1 -->🐛 Bug Fixes

- remove invalid debug_assert for symlink + package.json ([#1032](https://github.com/oxc-project/oxc-resolver/pull/1032)) (by @Boshen)

### <!-- 3 -->📚 Documentation

- map npm package links to npmx.dev ([#1028](https://github.com/oxc-project/oxc-resolver/pull/1028)) (by @Boshen)

### Contributors

* @Boshen

## [11.18.0](https://github.com/oxc-project/oxc-resolver/compare/v11.17.1...v11.18.0) - 2026-02-20

### <!-- 0 -->🚀 Features

- support NODE_PATH module lookup ([#1020](https://github.com/oxc-project/oxc-resolver/pull/1020)) (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]

## [11.17.1](https://github.com/oxc-project/oxc-resolver/compare/v11.17.0...v11.17.1) - 2026-02-08

### <!-- 4 -->⚡ Performance

- *(resolve)* reuse dot-prefixed subpath in exports/imports ([#1004](https://github.com/oxc-project/oxc-resolver/pull/1004)) (by @Boshen)
- *(cache)* remove package.json index arena indirection ([#1003](https://github.com/oxc-project/oxc-resolver/pull/1003)) (by @Boshen)
- *(tsconfig)* precompile wildcard path alias matcher ([#1001](https://github.com/oxc-project/oxc-resolver/pull/1001)) (by @Boshen)
- precompile alias match metadata in resolver hot path ([#999](https://github.com/oxc-project/oxc-resolver/pull/999)) (by @Boshen)

### <!-- 9 -->💼 Other

- add tsconfig paths alias scalability benchmark ([#1002](https://github.com/oxc-project/oxc-resolver/pull/1002)) (by @Boshen)

### Contributors

* @Boshen

## [11.17.0](https://github.com/oxc-project/oxc-resolver/compare/v11.16.4...v11.17.0) - 2026-01-29

### <!-- 0 -->🚀 Features

- allow access to inner data in error related types ([#990](https://github.com/oxc-project/oxc-resolver/pull/990)) (by @sapphi-red)

### Contributors

* @sapphi-red

## [11.16.4](https://github.com/oxc-project/oxc-resolver/compare/v11.16.3...v11.16.4) - 2026-01-23

### <!-- 1 -->🐛 Bug Fixes

- resolve clippy unnecessary_unwrap warning ([#980](https://github.com/oxc-project/oxc-resolver/pull/980)) (by @Boshen)

### Contributors

* @leegeunhyeok
* @Boshen

## [11.16.3](https://github.com/oxc-project/oxc-resolver/compare/v11.16.2...v11.16.3) - 2026-01-14

### <!-- 1 -->🐛 Bug Fixes

- prevent tsconfig cache pollution with separate raw and built caches ([#970](https://github.com/oxc-project/oxc-resolver/pull/970)) (by @Boshen)
- use `/fixtures` path for WASI target (by @Boshen)

### <!-- 3 -->📚 Documentation

- *(README.md)* update logo ([#968](https://github.com/oxc-project/oxc-resolver/pull/968)) (by @sapphi-red)

### <!-- 6 -->🧪 Testing

- use CARGO_MANIFEST_DIR instead `env::current_dir` (by @Boshen)
- fix skipped tests in options.test.mjs (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]
* @sapphi-red

## [11.16.1](https://github.com/oxc-project/oxc-resolver/compare/v11.16.0...v11.16.1) - 2025-12-24

### <!-- 1 -->🐛 Bug Fixes

- only recreate the cache when `yarn_pnp` is toggled ([#943](https://github.com/oxc-project/oxc-resolver/pull/943)) (by @Boshen)
- resolve absolute path to package with trailing slash ([#942](https://github.com/oxc-project/oxc-resolver/pull/942)) (by @Boshen)
- show yarn pnp errors as-is instead of NotFound error ([#939](https://github.com/oxc-project/oxc-resolver/pull/939)) (by @sapphi-red)

### <!-- 2 -->🚜 Refactor

- replace builtins.rs with nodejs-built-in-modules crate ([#940](https://github.com/oxc-project/oxc-resolver/pull/940)) (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]
* @sapphi-red

## [11.16.0](https://github.com/oxc-project/oxc-resolver/compare/v11.15.0...v11.16.0) - 2025-12-18

### <!-- 0 -->🚀 Features

- allow subpath imports that start with #/ ([#907](https://github.com/oxc-project/oxc-resolver/pull/907)) (by @Boshen)

### <!-- 1 -->🐛 Bug Fixes

- resolve solution tsconfig for auto discovered tsconfig ([#927](https://github.com/oxc-project/oxc-resolver/pull/927)) (by @Boshen)
- fix `clone_with_options` + `yarn_pnp: true` not working ([#916](https://github.com/oxc-project/oxc-resolver/pull/916)) (by @sapphi-red)

### <!-- 2 -->🚜 Refactor

- s/self.cache.as_ref()/&self.cache ([#910](https://github.com/oxc-project/oxc-resolver/pull/910)) (by @Boshen)

### <!-- 6 -->🧪 Testing

- Add a test to ensure NODEJS_BUILTINS is alphabetized. ([#926](https://github.com/oxc-project/oxc-resolver/pull/926)) (by @connorshea)
- add test cases for package imports starting with `#` or `#/` ([#905](https://github.com/oxc-project/oxc-resolver/pull/905)) (by @Boshen)

### Contributors

* @Boshen
* @connorshea
* @renovate[bot]
* @sapphi-red

## [11.15.0](https://github.com/oxc-project/oxc-resolver/compare/v11.14.2...v11.15.0) - 2025-12-04

### <!-- 0 -->🚀 Features

- [**breaking**] disallow manually passing a list of references to `TsconfigOptions::references` ([#902](https://github.com/oxc-project/oxc-resolver/pull/902)) (by @Boshen)
- support tsconfig `rootDirs` ([#885](https://github.com/oxc-project/oxc-resolver/pull/885)) (by @Boshen)
- *(napi)* expose resolve_file API as resolveFileSync and resolveFileAsync ([#900](https://github.com/oxc-project/oxc-resolver/pull/900)) (by @Boshen)

### <!-- 1 -->🐛 Bug Fixes

- fix resolution when resolving non-relative specifier on tsconfig baseUrl ([#903](https://github.com/oxc-project/oxc-resolver/pull/903)) (by @Boshen)
- add fallback for statx NOSYS error on old kernels ([#901](https://github.com/oxc-project/oxc-resolver/pull/901)) (by @Boshen)
- correct grammatical errors in documentation and comments ([#897](https://github.com/oxc-project/oxc-resolver/pull/897)) (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]

## [11.14.2](https://github.com/oxc-project/oxc-resolver/compare/v11.14.1...v11.14.2) - 2025-12-02

### <!-- 1 -->🐛 Bug Fixes

- resolve `node_modules/package/dir/foo.js` if `node_modules/package/dir/foo/` exists ([#896](https://github.com/oxc-project/oxc-resolver/pull/896)) (by @Boshen)

### <!-- 2 -->🚜 Refactor

- remove redundant PathBuf storage in CachedPath ([#891](https://github.com/oxc-project/oxc-resolver/pull/891)) (by @Boshen)

### Contributors

* @Boshen

## [11.14.1](https://github.com/oxc-project/oxc-resolver/compare/v11.14.0...v11.14.1) - 2025-11-28

### <!-- 1 -->🐛 Bug Fixes

- incorrect resolution when project reference extends a tsconfig without baseUrl ([#882](https://github.com/oxc-project/oxc-resolver/pull/882)) (by @Boshen) - #882
- store PathBuf with weak pointers to handle cache clearing ([#879](https://github.com/oxc-project/oxc-resolver/pull/879)) (by @Boshen) - #879

### <!-- 4 -->⚡ Performance

- remove an allocation from `CachedPath::module_directory` ([#880](https://github.com/oxc-project/oxc-resolver/pull/880)) (by @Boshen) - #880
- skip searching for node_modules/@scope/package.json ([#876](https://github.com/oxc-project/oxc-resolver/pull/876)) (by @Boshen) - #876
- remove the redundant `node_modules/package/index` cache value ([#875](https://github.com/oxc-project/oxc-resolver/pull/875)) (by @Boshen) - #875

### <!-- 6 -->🧪 Testing

- change all fixture directory names to dashed case ([#884](https://github.com/oxc-project/oxc-resolver/pull/884)) (by @Boshen) - #884

### Contributors

* @Boshen
* @sapphi-red

## [11.14.0](https://github.com/oxc-project/oxc-resolver/compare/v11.13.2...v11.14.0) - 2025-11-24

### <!-- 0 -->🚀 Features

- add `resolve_file` API for tsconfig auto discovery to work ([#860](https://github.com/oxc-project/oxc-resolver/pull/860)) (by @Boshen) - #860
- port tsconfck (find tsconfig files) ([#854](https://github.com/oxc-project/oxc-resolver/pull/854)) (by @Boshen) - #854
- add many.rs example for profiling resolver with many packages ([#836](https://github.com/oxc-project/oxc-resolver/pull/836)) (by @Boshen) - #836

### <!-- 1 -->🐛 Bug Fixes

- apply `conditionNames: ['node', 'import']` when resolving tsconfig extends ([#869](https://github.com/oxc-project/oxc-resolver/pull/869)) (by @Boshen) - #869
- do not resolve to `node_modules/pacakge/index` ([#849](https://github.com/oxc-project/oxc-resolver/pull/849)) (by @Boshen) - #849
- use std::fs::canonicalize as a fallback when canonicalize fails ([#835](https://github.com/oxc-project/oxc-resolver/pull/835)) (by @Boshen) - #835

### <!-- 2 -->🚜 Refactor

- remove the redundant `inner_resolver` from `load_pnp` ([#862](https://github.com/oxc-project/oxc-resolver/pull/862)) (by @Boshen) - #862
- improve `Debug` and `Display` for `CachedPath` ([#861](https://github.com/oxc-project/oxc-resolver/pull/861)) (by @Boshen) - #861
- too_many_arguments = "allow" ([#863](https://github.com/oxc-project/oxc-resolver/pull/863)) (by @Boshen) - #863
- change Tsconfig::parse to accept owned string; add replace_bom_with_whitespace ([#859](https://github.com/oxc-project/oxc-resolver/pull/859)) (by @Boshen) - #859
- remove the useless getters and setters from `CompilerOptions` ([#858](https://github.com/oxc-project/oxc-resolver/pull/858)) (by @Boshen) - #858
- add `Tsconfig:references_resolved` ([#856](https://github.com/oxc-project/oxc-resolver/pull/856)) (by @Boshen) - #856
- move tsconfig resolution related code to its own file ([#855](https://github.com/oxc-project/oxc-resolver/pull/855)) (by @Boshen) - #855
- use RwLock<Vec<Arc<PackageJson>> for package.json storage ([#838](https://github.com/oxc-project/oxc-resolver/pull/838)) (by @Boshen) - #838
- do not store is_symlink in CachedPathImpl ([#850](https://github.com/oxc-project/oxc-resolver/pull/850)) (by @Boshen) - #850
- remove CachedPathImpl::canonicaling ([#834](https://github.com/oxc-project/oxc-resolver/pull/834)) (by @Boshen) - #834

### <!-- 4 -->⚡ Performance

- cache all package.json resolutions for faster package.json lookup ([#853](https://github.com/oxc-project/oxc-resolver/pull/853)) (by @Boshen) - #853
- do not canonicalize the entry path ([#848](https://github.com/oxc-project/oxc-resolver/pull/848)) (by @Boshen) - #848
- remove Result from `CachedPathImpl::canonicalized` ([#847](https://github.com/oxc-project/oxc-resolver/pull/847)) (by @Boshen) - #847
- fast path for node_modules/package ([#839](https://github.com/oxc-project/oxc-resolver/pull/839)) (by @Boshen) - #839
- cache canonicalization results at every recursion level ([#843](https://github.com/oxc-project/oxc-resolver/pull/843)) (by @Boshen) - #843
- use IdentityHasher for visited set to avoid double hashing ([#837](https://github.com/oxc-project/oxc-resolver/pull/837)) (by @Boshen) - #837

### Contributors

* @Boshen
* @renovate[bot]

## [11.13.2](https://github.com/oxc-project/oxc-resolver/compare/v11.13.1...v11.13.2) - 2025-11-12

### <!-- 1 -->🐛 Bug Fixes

- remove AT_STATX_DONT_SYNC from statx calls ([#828](https://github.com/oxc-project/oxc-resolver/pull/828)) (by @Boshen) - #828

### <!-- 2 -->🚜 Refactor

- *(file_system)* deduplicate read methods and use Vec<u8> ([#816](https://github.com/oxc-project/oxc-resolver/pull/816)) (by @Boshen)

### Contributors

* @renovate[bot]
* @Boshen

## [11.13.1](https://github.com/oxc-project/oxc-resolver/compare/v11.13.0...v11.13.1) - 2025-11-04

### <!-- 1 -->🐛 Bug Fixes

- *(package_json)* re-read file for serde_json fallback in simd implementation ([#808](https://github.com/oxc-project/oxc-resolver/pull/808)) (by @Boshen)
- revert system file cache optimization on Linux ([#810](https://github.com/oxc-project/oxc-resolver/pull/810)) (by @Brooooooklyn) - #810
- skip loading tsconfig.json from virtual module paths ([#809](https://github.com/oxc-project/oxc-resolver/pull/809)) (by @sapphi-red) - #809

### <!-- 2 -->🚜 Refactor

- use cfg_if and rustix in read_to_string_bypass_system_cache ([#802](https://github.com/oxc-project/oxc-resolver/pull/802)) (by @Boshen) - #802

### <!-- 4 -->⚡ Performance

- optimize FileSystem metadata operations with rustix ([#800](https://github.com/oxc-project/oxc-resolver/pull/800)) (by @Boshen) - #800

### Contributors

* @Boshen
* @Brooooooklyn
* @sapphi-red
* @renovate[bot]

## [11.13.0](https://github.com/oxc-project/oxc-resolver/compare/v11.12.0...v11.13.0) - 2025-11-02

### <!-- 0 -->🚀 Features

- improve error message for empty package.json files ([#793](https://github.com/oxc-project/oxc-resolver/pull/793)) (by @Boshen) - #793

### <!-- 1 -->🐛 Bug Fixes

- don't drop canonicalized path by cache clear ([#791](https://github.com/oxc-project/oxc-resolver/pull/791)) (by @sapphi-red) - #791

### Contributors

* @sapphi-red
* @Boshen

## [11.12.0](https://github.com/oxc-project/oxc-resolver/compare/v11.11.1...v11.12.0) - 2025-10-27

### <!-- 0 -->🚀 Features

- improve PackagePathNotExported error message with condition names (by @Boshen)

### Contributors

* @Boshen

## [11.11.1](https://github.com/oxc-project/oxc-resolver/compare/v11.11.0...v11.11.1) - 2025-10-21

### <!-- 1 -->🐛 Bug Fixes

- derive Error for JSONError ([#779](https://github.com/oxc-project/oxc-resolver/pull/779)) (by @Boshen) - #779

### Contributors

* @Boshen

## [11.11.0](https://github.com/oxc-project/oxc-resolver/compare/v11.10.0...v11.11.0) - 2025-10-20

### <!-- 0 -->🚀 Features

- add big-endian support for package.json parsing ([#768](https://github.com/oxc-project/oxc-resolver/pull/768)) (by @Boshen) - #768
- add tsconfig discovery ([#758](https://github.com/oxc-project/oxc-resolver/pull/758)) (by @Boshen) - #758

### <!-- 1 -->🐛 Bug Fixes

- tsconfig paths should not be applied to paths inside node_modules ([#760](https://github.com/oxc-project/oxc-resolver/pull/760)) (by @Boshen) - #760

### <!-- 6 -->🧪 Testing

- add a tsconfig extend not found case ([#763](https://github.com/oxc-project/oxc-resolver/pull/763)) (by @Boshen) - #763

### Contributors

* @renovate[bot]
* @Boshen

## [11.10.0](https://github.com/oxc-project/oxc-resolver/compare/v11.9.0...v11.10.0) - 2025-10-17

### <!-- 0 -->🚀 Features

- add ESM file:// protocol support with comprehensive tests ([#746](https://github.com/oxc-project/oxc-resolver/pull/746)) (by @Boshen) - #746

### <!-- 2 -->🚜 Refactor

- remove normalize-path dependency, use internal PathUtil ([#742](https://github.com/oxc-project/oxc-resolver/pull/742)) (by @Boshen) - #742

### <!-- 4 -->⚡ Performance

- use simd-json for package.json parsing ([#761](https://github.com/oxc-project/oxc-resolver/pull/761)) (by @Boshen) - #761
- make url crate optional for wasm32 targets (by @Boshen)

### Contributors

* @Boshen
* @renovate[bot]

## [11.9.0](https://github.com/oxc-project/oxc-resolver/compare/v11.8.4...v11.9.0) - 2025-10-01

### <!-- 0 -->🚀 Features

- only resolve file:// protocol on windows ([#737](https://github.com/oxc-project/oxc-resolver/pull/737)) (by @Boshen) - #737

### <!-- 6 -->🧪 Testing

- improve test coverage for edge cases ([#740](https://github.com/oxc-project/oxc-resolver/pull/740)) (by @Boshen) - #740
- improve coverage for check_restrictions ([#739](https://github.com/oxc-project/oxc-resolver/pull/739)) (by @Boshen) - #739

### Contributors

* @Boshen

## [11.8.4](https://github.com/oxc-project/oxc-resolver/compare/v11.8.3...v11.8.4) - 2025-09-28

### <!-- 1 -->🐛 Bug Fixes

- ensure canonicalized paths remain accessible via strong references ([#733](https://github.com/oxc-project/oxc-resolver/pull/733)) (by @Boshen) - #733

### <!-- 4 -->⚡ Performance

- mark error path functions as #[cold] for better optimization ([#729](https://github.com/oxc-project/oxc-resolver/pull/729)) (by @Boshen) - #729

### Contributors

* @Boshen

## [11.8.3](https://github.com/oxc-project/oxc-resolver/compare/v11.8.2...v11.8.3) - 2025-09-23

### <!-- 1 -->🐛 Bug Fixes

- use `Weak` references for `CachedPath` to enable proper drop ([#727](https://github.com/oxc-project/oxc-resolver/pull/727)) (by @Boshen) - #727

### <!-- 2 -->🚜 Refactor

- remove a redundant path clone from PackageJson::parse ([#725](https://github.com/oxc-project/oxc-resolver/pull/725)) (by @Boshen) - #725
- split src/cache.rs into logical modules ([#714](https://github.com/oxc-project/oxc-resolver/pull/714)) (by @Boshen) - #714

### <!-- 6 -->🧪 Testing

- add memory leak test ([#726](https://github.com/oxc-project/oxc-resolver/pull/726)) (by @Boshen) - #726

### Contributors

* @Boshen
* @renovate[bot]

## [11.8.2](https://github.com/oxc-project/oxc-resolver/compare/v11.8.1...v11.8.2) - 2025-09-18

### <!-- 4 -->⚡ Performance

- bypass file system read cache if memory cache is available ([#707](https://github.com/oxc-project/oxc-resolver/pull/707)) (by @Brooooooklyn) - #707

### <!-- 6 -->🧪 Testing

- enable Windows global pnp case ([#703](https://github.com/oxc-project/oxc-resolver/pull/703)) (by @JounQin) - #703

### Contributors

* @Brooooooklyn
* @JounQin

## [11.8.1](https://github.com/oxc-project/oxc-resolver/compare/v11.8.0...v11.8.1) - 2025-09-16

### <!-- 9 -->💼 Other

- Revert "perf: use `memmap` to speed up file reading" ([#701](https://github.com/oxc-project/oxc-resolver/pull/701)) (by @Boshen) - #701

### Contributors

* @Boshen

## [11.8.0](https://github.com/oxc-project/oxc-resolver/compare/v11.7.2...v11.8.0) - 2025-09-15

### <!-- 0 -->🚀 Features

- add benchmark for package.json deserialization ([#698](https://github.com/oxc-project/oxc-resolver/pull/698)) (by @Boshen) - #698

### <!-- 4 -->⚡ Performance

- use `memmap` to speed up file reading ([#696](https://github.com/oxc-project/oxc-resolver/pull/696)) (by @Boshen) - #696

### Contributors

* @Boshen
* @renovate[bot]

## [11.7.2](https://github.com/oxc-project/oxc-resolver/compare/v11.7.1...v11.7.2) - 2025-09-12

### <!-- 4 -->⚡ Performance

- use `GetFileAttributesExW` for symlink metadata lookup on Windows ([#691](https://github.com/oxc-project/oxc-resolver/pull/691)) (by @sapphi-red) - #691

### Contributors

* @sapphi-red
* @renovate[bot]

## [11.7.0](https://github.com/oxc-project/oxc-resolver/compare/v11.6.2...v11.7.0) - 2025-08-25

### <!-- 0 -->🚀 Features

- *(tsconfig)* support `files` / `include` / `exclude` ([#659](https://github.com/oxc-project/oxc-resolver/pull/659)) (by @shulaoda)
- feat(tsconfig) support `allowJs` in `compilerOptions` ([#658](https://github.com/oxc-project/oxc-resolver/pull/658)) (by @shulaoda) - #658
- *(tsconfig)* complete inheritance of `compilerOptions` fields ([#657](https://github.com/oxc-project/oxc-resolver/pull/657)) (by @shulaoda)

### <!-- 1 -->🐛 Bug Fixes

- *(tsconfig)* respect Yarn PnP when resolving `extends` paths ([#656](https://github.com/oxc-project/oxc-resolver/pull/656)) (by @shulaoda)

### <!-- 6 -->🧪 Testing

- *(tsconfig)* tweak jsx `extends` tests ([#666](https://github.com/oxc-project/oxc-resolver/pull/666)) (by @shulaoda)

### <!-- 9 -->💼 Other

- Add comprehensive tests for tsconfig extends functionality ([#660](https://github.com/oxc-project/oxc-resolver/pull/660)) (by @Copilot) - #660

### Contributors

* @shulaoda
* @renovate[bot]
* @Copilot

## [11.6.2](https://github.com/oxc-project/oxc-resolver/compare/v11.6.1...v11.6.2) - 2025-08-20

### <!-- 1 -->🐛 Bug Fixes

- allow resolving `package?query#fragment` for packages with exports field ([#655](https://github.com/oxc-project/oxc-resolver/pull/655)) (by @sapphi-red) - #655

### <!-- 4 -->⚡ Performance

- improve `pattern_key_compare` ([#639](https://github.com/oxc-project/oxc-resolver/pull/639)) (by @Boshen) - #639
- most specifiers don't have escaped characters ([#636](https://github.com/oxc-project/oxc-resolver/pull/636)) (by @Boshen) - #636

### <!-- 6 -->🧪 Testing

- make tests pass on Windows ([#654](https://github.com/oxc-project/oxc-resolver/pull/654)) (by @sapphi-red) - #654

### Contributors

* @sapphi-red
* @renovate[bot]
* @Boshen

## [11.6.0](https://github.com/oxc-project/oxc-resolver/compare/v11.5.2...v11.6.0) - 2025-07-18

### <!-- 0 -->🚀 Features

- support pass closure to restriction ([#604](https://github.com/oxc-project/oxc-resolver/pull/604)) (by @JounQin) - #604

### <!-- 1 -->🐛 Bug Fixes

- support for resolving empty tsconfig file ([#602](https://github.com/oxc-project/oxc-resolver/pull/602)) (by @JounQin) - #602

### <!-- 9 -->💼 Other

- Expose the `ExtendsField` enum of TsConfig ([#607](https://github.com/oxc-project/oxc-resolver/pull/607)) (by @ostenbom) - #607

### Contributors

* @Boshen
* @JounQin
* @renovate[bot]
* @ostenbom

## [11.5.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v11.4.0...oxc_resolver-v11.5.0) - 2025-07-06

### <!-- 0 -->🚀 Features

- return proper errors when failed to find or read yarn pnp manifest ([#590](https://github.com/oxc-project/oxc-resolver/pull/590)) (by @Boshen) - #590
- add `yarn_pnp` logic to `FileSystem` ([#589](https://github.com/oxc-project/oxc-resolver/pull/589)) (by @Boshen) - #589
- *(resolver)* rework yarn manifest file look up ([#586](https://github.com/oxc-project/oxc-resolver/pull/586)) (by @Boshen)

### <!-- 2 -->🚜 Refactor

- remove `fs_cache` feature flag ([#588](https://github.com/oxc-project/oxc-resolver/pull/588)) (by @Boshen) - #588

### Contributors

* @Boshen

## [11.4.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v11.3.0...oxc_resolver-v11.4.0) - 2025-07-01

### <!-- 0 -->🚀 Features

- bump `pnp` to 0.11.0 ([#577](https://github.com/oxc-project/oxc-resolver/pull/577)) (by @Boshen) - #577

### Contributors

* @Boshen

## [11.3.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v11.2.1...oxc_resolver-v11.3.0) - 2025-06-26

### <!-- 0 -->🚀 Features

- align yarn pnp implementation ([#576](https://github.com/oxc-project/oxc-resolver/pull/576)) (by @Boshen) - #576
- *(resolver)* allow `exports` field in `require('../directory')` ([#572](https://github.com/oxc-project/oxc-resolver/pull/572)) (by @Boshen)
- *(napi)* add `ResolveResult::builtin` information ([#575](https://github.com/oxc-project/oxc-resolver/pull/575)) (by @Boshen)

### <!-- 3 -->📚 Documentation

- document `allowPackageExportsInDirectoryResolve` (by @Boshen)

### Contributors

* @Boshen

## [11.2.1](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v11.2.0...oxc_resolver-v11.2.1) - 2025-06-23

### <!-- 1 -->🐛 Bug Fixes

- avoid crash when encountering tsconfig circular extends ([#570](https://github.com/oxc-project/oxc-resolver/pull/570))
- *(napi)* ensure `pnp_manifest` is included with `yarn_pnp` feature ([#555](https://github.com/oxc-project/oxc-resolver/pull/555))

### <!-- 10 -->💼 Other

- *(rust)* `debug = false` in `[profile.dev]` and `[profile.test]` ([#554](https://github.com/oxc-project/oxc-resolver/pull/554))

### <!-- 3 -->📚 Documentation

- add ts config
- update `alias` and `fallback` options type and description ([#557](https://github.com/oxc-project/oxc-resolver/pull/557))

## [11.2.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v11.1.0...oxc_resolver-v11.2.0) - 2025-06-05

### <!-- 0 -->Features

- *(napi)* add `tracing-subscriber` feature; turned on by default ([#546](https://github.com/oxc-project/oxc-resolver/pull/546))

## [11.1.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v11.0.0...oxc_resolver-v11.1.0) - 2025-06-01

### <!-- 0 -->Features

- support module type for TS files ([#538](https://github.com/oxc-project/oxc-resolver/pull/538))

## [11.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v10.0.0...oxc_resolver-v11.0.0) - 2025-05-28

### <!-- 0 -->Features

- implement module type resolution algorithm `ESM_FILE_FORMAT` from the spec ([#535](https://github.com/oxc-project/oxc-resolver/pull/535))

### <!-- 3 -->Documentation

- *(README)* clarify algorithm specification

### <!-- 7 -->Chore

- *(deps)* lock file maintenance rust crates ([#530](https://github.com/oxc-project/oxc-resolver/pull/530))

## [10.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v9.0.2...oxc_resolver-v10.0.0) - 2025-05-20

### <!-- 0 -->Features

- *(napi)* upgrade NAPI-RS to 3.0.0-beta.1 ([#525](https://github.com/oxc-project/oxc-resolver/pull/525))

### <!-- 4 -->Refactor

- [**breaking**] set clippy `avoid-breaking-exported-api = false` ([#519](https://github.com/oxc-project/oxc-resolver/pull/519))

### <!-- 7 -->Chore

- *(deps)* lock file maintenance ([#523](https://github.com/oxc-project/oxc-resolver/pull/523))
- *(deps)* update dependency rust to v1.87.0 ([#520](https://github.com/oxc-project/oxc-resolver/pull/520))
- sync napi cfg on global_allocator
- *(napi)* adjust mimalloc features ([#515](https://github.com/oxc-project/oxc-resolver/pull/515))

## [9.0.1](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v9.0.0...oxc_resolver-v9.0.1) - 2025-05-09

### <!-- 1 -->Bug Fixes

- oxc_resolver_napi dependency version

## [9.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v8.0.0...oxc_resolver-v9.0.0) - 2025-05-09

### <!-- 1 -->Bug Fixes

- hash import does not need to load from node_modules ([#501](https://github.com/oxc-project/oxc-resolver/pull/501))

### <!-- 7 -->Chore

- add `--tsconfig` to example ([#505](https://github.com/oxc-project/oxc-resolver/pull/505))
- publish `oxc_napi_resolver` ([#496](https://github.com/oxc-project/oxc-resolver/pull/496))

## [8.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v7.0.1...oxc_resolver-v8.0.0) - 2025-05-01

### <!-- 1 -->Bug Fixes

- fix incorrect return of package.json when a workspace module has `node_modules` ([#482](https://github.com/oxc-project/oxc-resolver/pull/482))

### <!-- 2 -->Performance

- cache whether a path is `node_modules` or inside `node_modules` ([#490](https://github.com/oxc-project/oxc-resolver/pull/490))
- remove a useless `load_as_directory` call ([#487](https://github.com/oxc-project/oxc-resolver/pull/487))

### <!-- 4 -->Refactor

- [**breaking**] remove `description_files` option ([#488](https://github.com/oxc-project/oxc-resolver/pull/488))
- [**breaking**] remove `modules` options ([#484](https://github.com/oxc-project/oxc-resolver/pull/484))

## [7.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v6.0.2...oxc_resolver-v7.0.0) - 2025-04-29

### <!-- 1 -->Bug Fixes

- return the enclosing `package.json` if it is inside `node_modules` ([#476](https://github.com/oxc-project/oxc-resolver/pull/476))

### <!-- 4 -->Refactor

- add `Debug` to `FsCachedPath` ([#478](https://github.com/oxc-project/oxc-resolver/pull/478))

## [6.0.1](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v6.0.0...oxc_resolver-v6.0.1) - 2025-04-25

### <!-- 1 -->Bug Fixes

- handle package.json and tsconfig.json with BOM ([#463](https://github.com/oxc-project/oxc-resolver/pull/463))

### <!-- 2 -->Performance

- avoid double call to `parse_package_specifier` ([#465](https://github.com/oxc-project/oxc-resolver/pull/465))

## [6.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v5.3.0...oxc_resolver-v6.0.0) - 2025-04-22

### <!-- 1 -->Bug Fixes

- properly handle DOS device paths in strip_windows_prefix ([#455](https://github.com/oxc-project/oxc-resolver/pull/455))

## [5.3.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v5.2.0...oxc_resolver-v5.3.0) - 2025-04-19

### <!-- 0 -->Features

- deserialize `preserve_value_imports` and `imports_not_used_as_values` from `compilerOptions` ([#457](https://github.com/oxc-project/oxc-resolver/pull/457))
- deserialize `target` from `compilerOptions` ([#456](https://github.com/oxc-project/oxc-resolver/pull/456))

## [5.2.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v5.1.1...oxc_resolver-v5.2.0) - 2025-04-08

### <!-- 1 -->Bug Fixes

- resolve `${configDir}` in tsconfig `compilerOptions.baseUrl` ([#450](https://github.com/oxc-project/oxc-resolver/pull/450))

## [5.1.1](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v5.1.0...oxc_resolver-v5.1.1) - 2025-04-04

### <!-- 1 -->Bug Fixes

- handle query and fragment in pacakge.json `exports` and `imports` field ([#443](https://github.com/oxc-project/oxc-resolver/pull/443))

## [5.1.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v5.0.1...oxc_resolver-v5.1.0) - 2025-04-02

### <!-- 0 -->Features

- resolve emitDecoratorMetadata in tsconfig ([#439](https://github.com/oxc-project/oxc-resolver/pull/439))

### <!-- 3 -->Documentation

- fix an incorrect comment on `Context::missing_dependencies`

## [5.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v4.2.0...oxc_resolver-v5.0.0) - 2025-03-07

### <!-- 0 -->Features

- [**breaking**] Rust Edition 2024 ([#402](https://github.com/oxc-project/oxc-resolver/pull/402))
- deserialize `verbatim_module_syntax` from compilerOptions ([#411](https://github.com/oxc-project/oxc-resolver/pull/411))

### <!-- 4 -->Refactor

- remove papaya `.collector(seize::Collector::new())` call ([#393](https://github.com/oxc-project/oxc-resolver/pull/393))

## [4.2.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v4.1.0...oxc_resolver-v4.2.0) - 2025-02-19

### <!-- 0 -->Features

- support wildcard `*` in alias plugin (#388)

## [4.1.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v4.0.1...oxc_resolver-v4.1.0) - 2025-02-14

### <!-- 0 -->Features

- merge options from extends tsconfig.json (#375)
- add more fields in tsconfig#CompilerOptionsSerde (#374)

### <!-- 1 -->Bug Fixes

- fix bench

## [4.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v3.0.3...oxc_resolver-v4.0.0) - 2025-01-20

### <!-- 0 -->Features

- [**breaking**] generic fs cache `type Resolver = ResolverGeneric<FsCache<FileSystemOs>>` (#358)
- [**breaking**] `PackageJson` and `TsConfig` traits (#360)

### <!-- 2 -->Performance

- use papaya instead of dashmap (#356)

## [3.0.3](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v3.0.2...oxc_resolver-v3.0.3) - 2024-12-14

### <!-- 1 -->Bug Fixes

- try browsers field and alias before resolving directory in node_modules (#349)

## [3.0.2](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v3.0.1...oxc_resolver-v3.0.2) - 2024-12-13

### <!-- 1 -->Bug Fixes

- special case for aliasing `@/` (#348)
- normalize resolved result on Windows for root (#345)

### <!-- 4 -->Refactor

- replace UnsafeCell with RefCell (#346)

## [3.0.1](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v3.0.0...oxc_resolver-v3.0.1) - 2024-12-12

### <!-- 2 -->Performance

- try directory first in `node_modules` (#340)

## [3.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v2.1.1...oxc_resolver-v3.0.0) - 2024-12-11

### Added

- [**breaking**] replace `FileSystem::canonicalize` with `FileSystem::read_link` (#331)

### Other

- guard `load_alias` on hot path (#339)

## [2.1.1](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v2.1.0...oxc_resolver-v2.1.1) - 2024-11-22

### Performance

- reduce hash while resolving package.json ([#319](https://github.com/oxc-project/oxc-resolver/pull/319))
- reduce memory allocation while normalizing package path ([#318](https://github.com/oxc-project/oxc-resolver/pull/318))
- reduce memory allocation while resolving package.json ([#317](https://github.com/oxc-project/oxc-resolver/pull/317))
- use `path.as_os_str().hash()` instead of `path.hash()` ([#316](https://github.com/oxc-project/oxc-resolver/pull/316))
- reduce memory allocation by using a thread_local path for path methods ([#315](https://github.com/oxc-project/oxc-resolver/pull/315))

### Other

- remove the deprecated simdutf8 aarch64_neon feature
- mention extension must start with a `.` in `with_extension` ([#313](https://github.com/oxc-project/oxc-resolver/pull/313))

## [2.1.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v2.0.1...oxc_resolver-v2.1.0) - 2024-11-20

### Added

- add `Resolver::resolve_tsconfig` API ([#312](https://github.com/oxc-project/oxc-resolver/pull/312))

### Fixed

- don't panic when resolving `/` with `roots` ([#310](https://github.com/oxc-project/oxc-resolver/pull/310))
- use same UNC path normalization logic with libuv ([#306](https://github.com/oxc-project/oxc-resolver/pull/306))

### Other

- *(deps)* update rust crates to v1.0.215
- fix symlink test init on windows ([#307](https://github.com/oxc-project/oxc-resolver/pull/307))

## [2.0.1](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v2.0.0...oxc_resolver-v2.0.1) - 2024-11-08

### Other

- `cargo upgrade` && `pnpm upgrade`
- bring back the symlink optimization ([#298](https://github.com/oxc-project/oxc-resolver/pull/298))
- *(deps)* update rust crate criterion2 to v2

## [2.0.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v1.12.0...oxc_resolver-v2.0.0) - 2024-10-22

### Added

- [**breaking**] add `add ResolveError::Builtin::is_runtime_module` ([#272](https://github.com/oxc-project/oxc-resolver/pull/272))

### Fixed

- use `fs::canonicalize` to cover symlink edge cases ([#284](https://github.com/oxc-project/oxc-resolver/pull/284))
- extensionAlias cannot resolve mathjs ([#273](https://github.com/oxc-project/oxc-resolver/pull/273))

## [1.12.0](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.11.0...oxc_resolver-v1.12.0) - 2024-09-25

### Added

- [**breaking**] mark `ResolveError` #[non_exhaustive] ([#252](https://github.com/oxc-project/oxc_resolver/pull/252))
- show tried extension aliases in `ResolveError::ExtensionAlias` ([#251](https://github.com/oxc-project/oxc_resolver/pull/251))
- give a specific error for matched alias not found ([#238](https://github.com/oxc-project/oxc_resolver/pull/238))

## [1.11.0](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.10.2...oxc_resolver-v1.11.0) - 2024-08-26

### Added
- use simdutf8 to validate UTF-8 when reading files ([#237](https://github.com/oxc-project/oxc_resolver/pull/237))
- Yarn PnP (behind a feature flag) ([#217](https://github.com/oxc-project/oxc_resolver/pull/217))

## [1.10.2](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.10.1...oxc_resolver-v1.10.2) - 2024-07-16

### Chore
- Release FreeBSD

## [1.10.1](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.10.0...oxc_resolver-v1.10.1) - 2024-07-15

### Fixed
- resolve module `ipaddr.js` correctly when `extensionAlias` is provided ([#228](https://github.com/oxc-project/oxc_resolver/pull/228))

## [1.10.0](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.9.4...oxc_resolver-v1.10.0) - 2024-07-11

### Added
- *(napi)* expose module type info in ResolveResult ([#223](https://github.com/oxc-project/oxc_resolver/pull/223))

### Fixed
- remove `#[cfg(target_os = "windows")]` logic in `canonicalize` ([#221](https://github.com/oxc-project/oxc_resolver/pull/221))

### Other
- update `cargo deny` ([#222](https://github.com/oxc-project/oxc_resolver/pull/222))
- pin crate-ci/typos version

## [1.9.4](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.9.3...oxc_resolver-v1.9.4) - 2024-07-10

### Other
- use custom canonicalize impl to avoid useless syscall ([#220](https://github.com/oxc-project/oxc_resolver/pull/220))
- add symlink fixtures ([#219](https://github.com/oxc-project/oxc_resolver/pull/219))

## [1.9.3](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v1.9.2...oxc_resolver-v1.9.3) - 2024-07-03

### Fixed
- tsconfig project reference it self should throw error ([#211](https://github.com/oxc-project/oxc-resolver/pull/211))

### Other
- *(napi)* make napi binary smaller with minimal tracing features ([#213](https://github.com/oxc-project/oxc-resolver/pull/213))
- *(napi)* remove tokio ([#212](https://github.com/oxc-project/oxc-resolver/pull/212))
- *(deps)* update rust crate dashmap to v6 ([#209](https://github.com/oxc-project/oxc-resolver/pull/209))

## [1.9.2](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.9.1...oxc_resolver-v1.9.2) - 2024-06-30

### Added
- *(napi)* add tracing via `OXC_LOG:DEBUG` ([#202](https://github.com/oxc-project/oxc_resolver/pull/202))

### Other
- document directory is an absolute path for `resolve(directory, specifier)` ([#206](https://github.com/oxc-project/oxc_resolver/pull/206))
- add a broken tsconfig test ([#205](https://github.com/oxc-project/oxc_resolver/pull/205))
- improve code coverage for src/error.rs ([#204](https://github.com/oxc-project/oxc_resolver/pull/204))
- skip resolving extension alias when `options.extension_alias` is empty ([#203](https://github.com/oxc-project/oxc_resolver/pull/203))
- add npm badge to crates.io

## [1.9.1](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.9.0...oxc_resolver-v1.9.1) - 2024-06-29

### Added
- strip symbols and enable LTO ([#197](https://github.com/oxc-project/oxc_resolver/pull/197))

### Other
- improve call to `Path::ends_with` ([#199](https://github.com/oxc-project/oxc_resolver/pull/199))
- list [profile.release] explicitly ([#198](https://github.com/oxc-project/oxc_resolver/pull/198))

## [1.9.0](https://github.com/oxc-project/oxc-resolver/compare/oxc_resolver-v1.8.4...oxc_resolver-v1.9.0) - 2024-06-28

### Added
- export package.json `type` and `sideEffects` field by default for bundlers ([#196](https://github.com/oxc-project/oxc-resolver/pull/196))

## [1.8.4](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.8.3...oxc_resolver-v1.8.4) - 2024-06-27

### Other
- skip searching for package.json when `alias_fields` is not provided ([#194](https://github.com/oxc-project/oxc_resolver/pull/194))

## [1.8.3](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.8.3...oxc_resolver-v1.8.2) - 2024-06-26

* *(napi*) release wasi build

## [1.8.2](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.8.2...oxc_resolver-v1.8.1) - 2024-06-24

### Added
- *(napi)* add async API ([#191](https://github.com/oxc-project/oxc_resolver/pull/191))

## [1.8.1](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.8.0...oxc_resolver-v1.8.1) - 2024-05-31

### Fixed
- alias value should try fragment as path ([#172](https://github.com/oxc-project/oxc_resolver/pull/172))

## [1.8.0](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.7.0...oxc_resolver-v1.8.0) - 2024-05-27

### Added
- [**breaking**] remove the constraint on packages exports `default` must be the last one ([#171](https://github.com/oxc-project/oxc_resolver/pull/171))
- [**breaking**] return `ResolveError:Builtin("node:{specifier}")` from package imports and exports ([#165](https://github.com/oxc-project/oxc_resolver/pull/165))

### Fixed
- alias not found should return error ([#168](https://github.com/oxc-project/oxc_resolver/pull/168))

### Other
- add panic test for extensions without a leading dot ([#150](https://github.com/oxc-project/oxc_resolver/pull/150))
- add test case for empty alias fields ([#149](https://github.com/oxc-project/oxc_resolver/pull/149))

## [1.7.0](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.6.7...oxc_resolver-v1.7.0) - 2024-04-24

### Added
- add `imports_fields` option ([#138](https://github.com/oxc-project/oxc_resolver/pull/138))
- substitute path that starts with `${configDir}/` in tsconfig.compilerOptions.paths ([#136](https://github.com/oxc-project/oxc_resolver/pull/136))

### Fixed
- RootsPlugin debug_assert on windows ([#145](https://github.com/oxc-project/oxc_resolver/pull/145))
- RootsPlugin should fall through if it fails to resolve the roots ([#144](https://github.com/oxc-project/oxc_resolver/pull/144))
- lazily read package.json.exports for shared resolvers ([#137](https://github.com/oxc-project/oxc_resolver/pull/137))

### Other
- remove `PartialEq` and `Eq` from `Specifier` ([#148](https://github.com/oxc-project/oxc_resolver/pull/148))
- add test case for tsconfig paths alias fall through ([#147](https://github.com/oxc-project/oxc_resolver/pull/147))
- use `cargo shear`
- fix test not failing the jobs property ([#146](https://github.com/oxc-project/oxc_resolver/pull/146))
- lazily read package.json.browser_fields for shared resolvers ([#142](https://github.com/oxc-project/oxc_resolver/pull/142))
- avoid an extra allocation in `load_extensions`
- ignore code coverage for `Display` on `ResolveOptions` ([#140](https://github.com/oxc-project/oxc_resolver/pull/140))
- remove the browser field lookup in `resolve_esm_match` ([#141](https://github.com/oxc-project/oxc_resolver/pull/141))
- remove the extra `condition_names` from `package_exports_resolve`

## [1.6.7](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.6.6...oxc_resolver-v1.6.7) - 2024-04-22

### Fixed
- incorrect resolution when using shared resolvers with different `main_fields` ([#134](https://github.com/oxc-project/oxc_resolver/pull/134))

## [1.6.6](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.6.5...oxc_resolver-v1.6.6) - 2024-04-22

### Other
- print resolve options while debug tracing ([#133](https://github.com/oxc-project/oxc_resolver/pull/133))

## [1.6.5](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.6.4...oxc_resolver-v1.6.5) - 2024-04-10

### Fixed
- canonicalize is not supported on wasi target ([#124](https://github.com/oxc-project/oxc_resolver/pull/124))

### Other
- document feature flags

## [1.6.4](https://github.com/oxc-project/oxc_resolver/compare/oxc_resolver-v1.6.3...oxc_resolver-v1.6.4) - 2024-03-29

### Docs

* improve terminology and clarify contexts
