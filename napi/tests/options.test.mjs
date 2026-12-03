import * as path from "node:path";
import { assert, describe, it } from "vite-plus/test";

import { ResolverFactory } from "../index.js";
import { normalizePath } from "./utils.mjs";

const fixtureDir = path.resolve(
  import.meta.dirname,
  "../../fixtures/enhanced-resolve/test/fixtures",
);

describe("option", () => {
  describe("aliasFields", () => {
    it("should allow field string ", () => {
      const resolver = new ResolverFactory({ aliasFields: ["browser"] });
      assert.match(
        normalizePath(resolver.sync(fixtureDir, "./browser-module/lib/replaced.js").path),
        /browser-module\/lib\/browser\.js$/,
      );
    });
    it("should allow json path array", () => {
      const resolver = new ResolverFactory({
        aliasFields: [["innerBrowser1", "field", "browser"]],
      });

      assert.match(
        normalizePath(resolver.sync(fixtureDir, "./browser-module/lib/main1.js").path),
        /browser-module\/lib\/main\.js$/,
      );
    });
  });

  describe("exportsFields", () => {
    const createTest = (exportsFields) => {
      const resolver = new ResolverFactory({ exportsFields });
      assert.match(
        normalizePath(
          resolver.sync(path.resolve(fixtureDir, "./exports-field3"), "exports-field").path,
        ),
        /\/exports-field\/src\/index\.js$/,
      );
    };
    it("should allow string as field item", () => createTest(["broken"]));
    it("should allow json path array as field item", () => createTest([["broken"]]));
  });

  describe("mainFields", () => {
    const createTest = (mainFields) => {
      const resolver = new ResolverFactory({ mainFields });
      assert.match(normalizePath(resolver.sync(fixtureDir, "../..").path), /\/lib\/index\.js$/);
    };
    it("should use `'main'` as default", () => createTest(undefined));
    it("should allow field string", () => createTest("main"));
    it("should allow field array", () => createTest(["main"]));
  });

  describe("restrictions", () => {
    const dir = path.resolve(fixtureDir, "restrictions");
    const resolvePath = (options, request) => {
      const result = new ResolverFactory(options).sync(dir, request);
      return result.path === undefined ? result.error : normalizePath(result.path);
    };

    it("should respect a RegExp restriction", () => {
      const result = resolvePath(
        { extensions: [".js"], restrictions: [/\.(sass|scss|css)$/] },
        "pck1",
      );
      assert.equal(result, "Cannot find module 'pck1'");
    });

    it("should try to find an alternative for a RegExp restriction", () => {
      const restrictions = [/\.(sass|scss|css)$/];
      assert.match(
        resolvePath({ extensions: [".js", ".css"], mainFiles: ["index"], restrictions }, "pck1"),
        /\/restrictions\/node_modules\/pck1\/index\.css$/,
      );
      assert.match(
        resolvePath(
          { extensions: [".js", ".css"], mainFields: ["main", "style"], restrictions },
          "pck2",
        ),
        /\/restrictions\/node_modules\/pck2\/index\.css$/,
      );
      assert.match(
        resolvePath(
          { extensions: [".js"], mainFields: ["main", "module", "style"], restrictions },
          "pck2",
        ),
        /\/restrictions\/node_modules\/pck2\/index\.css$/,
      );
    });

    it("should honour RegExp flags", () => {
      const options = (restriction) => ({
        extensions: [".js", ".css"],
        restrictions: [restriction],
      });
      assert.match(
        resolvePath(options(/\.CSS$/i), "pck1"),
        /\/restrictions\/node_modules\/pck1\/index\.css$/,
      );
      assert.equal(resolvePath(options(/\.CSS$/), "pck1"), "Cannot find module 'pck1'");
      // A sticky match must start at the beginning of the path.
      assert.equal(resolvePath(options(/\.css$/y), "pck1"), "Cannot find module 'pck1'");
      assert.match(
        resolvePath(options(/.*\.css$/y), "pck1"),
        /\/restrictions\/node_modules\/pck1\/index\.css$/,
      );
    });

    it("should respect a string restriction", () => {
      // `pck2`'s `main` points outside of `dir`.
      assert.equal(
        resolvePath({ extensions: [".js"], restrictions: [dir] }, "pck2"),
        "Cannot find module 'pck2'",
      );
      assert.match(
        resolvePath({ extensions: [".js"], restrictions: [dir] }, "pck1"),
        /\/restrictions\/node_modules\/pck1\/index\.js$/,
      );
    });

    it("should respect restriction objects", () => {
      assert.equal(
        resolvePath({ extensions: [".js"], restrictions: [{ path: dir }] }, "pck2"),
        "Cannot find module 'pck2'",
      );
      assert.match(
        resolvePath(
          { extensions: [".js", ".css"], restrictions: [{ regex: "\\.(sass|scss|css)$" }] },
          "pck1",
        ),
        /\/restrictions\/node_modules\/pck1\/index\.css$/,
      );
    });

    it("should reject invalid restrictions", () => {
      for (const restriction of [{}, { path: dir, regex: "css" }, 1, { regex: "(" }]) {
        assert.throws(() => new ResolverFactory({ restrictions: [restriction] }));
      }
    });
  });
});
