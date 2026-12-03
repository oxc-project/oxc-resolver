import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { assert, expect, test } from "vite-plus/test";

import { ResolverFactory } from "../index.js";

const currentDir = join(fileURLToPath(import.meta.url), "..");
const fixturesDir = join(currentDir, "..", "..", "fixtures", "tsconfig");

test("resolves the tsconfig for a source file", () => {
  const resolver = new ResolverFactory({ tsconfig: "auto" });
  const result = resolver.findTsconfigSync(join(fixturesDir, "main.ts"));

  assert.isNotNull(result);
  assert.deepEqual(result.tsconfig.compilerOptions.paths, {
    "ts-path": [join(fixturesDir, "src", "foo.js")],
  });
  assert.deepEqual(result.tsconfigFilePaths, [join(fixturesDir, "tsconfig.json")]);
});

test("asynchronously uses an explicit tsconfig", async () => {
  const tsconfigPath = join(fixturesDir, "cases", "extends-chain", "tsconfig.json");
  const resolver = new ResolverFactory({
    tsconfig: { configFile: tsconfigPath, references: "auto" },
  });
  const result = await resolver.findTsconfigAsync(join(fixturesDir, "main.ts"));

  assert.isNotNull(result);
  assert.equal(result.tsconfig.compilerOptions.experimentalDecorators, true);
  assert.equal(result.tsconfig.compilerOptions.target, "ES2022");
  assert.equal(result.tsconfig.compilerOptions.module, "ESNext");
  // The tsconfig, then what it extends, nearest first.
  assert.deepEqual(result.tsconfigFilePaths, [
    tsconfigPath,
    join(fixturesDir, "cases", "extends-chain", "intermediate-tsconfig.json"),
    join(fixturesDir, "cases", "extends-chain", "base-tsconfig.json"),
  ]);
});

test("rejects when the given tsconfig cannot be parsed", async () => {
  const resolver = new ResolverFactory({
    tsconfig: { configFile: join(fixturesDir, "tsconfig_broken.json") },
  });
  const filename = join(fixturesDir, "main.ts");
  assert.throws(() => resolver.findTsconfigSync(filename), /tsconfig_broken\.json/);
  await expect(resolver.findTsconfigAsync(filename)).rejects.toThrow(/tsconfig_broken\.json/);
});

test("lists an extended tsconfig that cannot be parsed", () => {
  // `base.json` is not valid JSON. The tsconfig still loads, and the file is listed so that a
  // watcher sees it being fixed.
  const tsconfigDir = join(fixturesDir, "cases", "extends-unparsable");
  const tsconfigPath = join(tsconfigDir, "tsconfig.json");
  const resolver = new ResolverFactory({ tsconfig: { configFile: tsconfigPath } });
  const result = resolver.findTsconfigSync(join(fixturesDir, "main.ts"));

  assert.isNotNull(result);
  assert.equal(result.tsconfig.compilerOptions.module, "ESNext");
  assert.deepEqual(result.tsconfigFilePaths, [tsconfigPath, join(tsconfigDir, "base.json")]);
});

test("returns supported compiler options", () => {
  const tsconfigDir = join(fixturesDir, "cases", "extends");
  const tsconfigPath = join(tsconfigDir, "tsconfig.json");
  const resolver = new ResolverFactory({ tsconfig: { configFile: tsconfigPath } });
  const result = resolver.findTsconfigSync(join(fixturesDir, "main.ts"));

  assert.isNotNull(result);
  assert.include(result.tsconfig.compilerOptions, {
    strict: true,
    strictNullChecks: false,
    outDir: join(tsconfigDir, "dist"),
    declarationDir: join(tsconfigDir, "types"),
    resolveJsonModule: true,
    checkJs: false,
  });
});

test("returns null when no tsconfig exists", () => {
  const resolver = new ResolverFactory({ tsconfig: "auto" });
  // No directory above this file has a `tsconfig.json`.
  const result = resolver.findTsconfigSync(
    join(fixturesDir, "..", "enhanced-resolve", "test", "fixtures", "a.js"),
  );

  assert.isNull(result);
});

test("returns null in strict mode when no tsconfig lists the file", () => {
  // `fixtures/integration/tsconfig.json` does not have `allowJs`, so it does not list the file.
  const file = join(fixturesDir, "..", "integration", "misc", "index.js");

  assert.isNull(new ResolverFactory({ tsconfig: "auto-strict" }).findTsconfigSync(file));
  // By default the file gets the nearest tsconfig.
  assert.deepEqual(
    new ResolverFactory({ tsconfig: "auto" }).findTsconfigSync(file).tsconfigFilePaths,
    [join(fixturesDir, "..", "integration", "tsconfig.json")],
  );
});

test("gives a file no tsconfig lists the nearest tsconfig, unless discovery is strict", () => {
  // `tsconfig.json` has `include: ["src"]`, and the importer is `scripts/tool.ts`.
  const dir = join(fixturesDir, "..", "tsconfig-conformance", "imported-outside-include");
  const importer = join(dir, "scripts", "tool.ts");
  const options = { extensions: [".ts"] };
  const resolve = (tsconfig) =>
    new ResolverFactory({ ...options, tsconfig }).resolveFileSync(importer, "@/x").path;

  assert.equal(resolve("auto"), join(dir, "lib", "x.ts"));
  assert.isUndefined(resolve("auto-strict"));
  // Any other string has always meant `'auto'`.
  assert.equal(resolve("automatic"), join(dir, "lib", "x.ts"));
});

test("applies customConditions and moduleSuffixes of the tsconfig", () => {
  const conformanceDir = join(fixturesDir, "..", "tsconfig-conformance");
  const resolver = new ResolverFactory({ tsconfig: "auto", extensions: [".ts"] });

  const conditions = join(conformanceDir, "custom-conditions");
  const conditionsImporter = join(conditions, "src", "main.ts");
  assert.deepEqual(
    resolver.findTsconfigSync(conditionsImporter).tsconfig.compilerOptions.customConditions,
    ["source"],
  );
  const source = join(conditions, "node_modules", "dep", "source.ts");
  assert.equal(resolver.resolveFileSync(conditionsImporter, "dep").path, source);
  assert.equal(resolver.resolveDtsSync(conditionsImporter, "dep").path, source);

  const suffixes = join(conformanceDir, "module-suffixes");
  const suffixesImporter = join(suffixes, "src", "main.ts");
  assert.deepEqual(
    resolver.findTsconfigSync(suffixesImporter).tsconfig.compilerOptions.moduleSuffixes,
    [".ios", ""],
  );
  const ios = join(suffixes, "src", "util.ios.ts");
  assert.equal(resolver.resolveFileSync(suffixesImporter, "./util").path, ios);
  assert.equal(resolver.resolveDtsSync(suffixesImporter, "./util").path, ios);
});
