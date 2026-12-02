// Conformance of tsconfig handling against TypeScript.
//
// Every directory under `fixtures/tsconfig-conformance/` is a scenario: a small project plus a
// `conformance.json` listing imports to check. For each import this file asks TypeScript (see
// `tsconfig-conformance-oracle.mjs`) which tsconfig the importing file belongs to and what the
// specifier resolves to there, then requires `resolveFileSync` to give the same answer in every
// discovery mode. Nothing here states what the right answer is; TypeScript does, at run time.
//
// `conformance.json`:
//
//   {
//     "description": "why the scenario exists",
//     "checks": [{
//       "importer": "src/main.ts",        // must contain `import "<specifier>"`
//       "specifier": "@/a",
//       "program": "tsconfig.json",       // optional: use this project instead of asking
//                                         // TypeScript's project service for the owner
//       "todo": "#1234",                  // known divergence that is going to be fixed
//       "deviation": {                    // divergence that is kept on purpose
//         "resolved": "src/a.ts", "reason": "…"
//       }
//     }]
//   }
//
// A `todo` that starts to match TypeScript fails the run, so the change that fixes it has to
// delete the mark. A `deviation` pins what oxc-resolver returns instead and fails once
// TypeScript agrees with it.
//
// A mark applies to every discovery mode. To mark one mode, key it by the mode:
// `"todo": { "auto-strict": "#1234" }`, `"deviation": { "auto": { "resolved": …, "reason": … } }`.
// A mark may carry `"when": "case-insensitive-fs" | "case-sensitive-fs"`.

import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

import { afterAll, assert, beforeAll, describe, test } from "vite-plus/test";

import { ResolverFactory } from "../index.js";

const testsDir = dirname(fileURLToPath(import.meta.url));
const root = realpathSync.native(join(testsDir, "..", "..", "fixtures", "tsconfig-conformance"));

/**
 * Discovery modes under test, as passed to the `tsconfig` option.
 *
 * `auto-strict` is the mode that does what TypeScript does. `auto` differs from it for a file
 * no tsconfig lists: TypeScript has such a file in a project only when a file of the project
 * imports it, which a resolver cannot know, so `auto` gives it the nearest tsconfig. Where
 * TypeScript leaves the file in no project, that is a deviation of `auto`.
 */
const MODES = ["auto", "auto-strict"];

/** What TypeScript resolves with in `bundler` mode, expressed as resolver options. */
const OPTIONS = {
  extensions: [".ts", ".tsx", ".d.ts", ".js", ".jsx", ".json"],
  conditionNames: ["import", "types"],
};

const scenarios = readdirSync(root, { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

const caseInsensitiveFs = existsSync(join(root, scenarios[0]).toUpperCase());

/** `scenario` -> check index -> TypeScript's answer. */
const oracle = new Map();
let oracleError;

function runOracle() {
  // A tsconfig above the fixtures would own every file the scenarios leave unowned.
  for (let dir = dirname(root); dir !== dirname(dir); dir = dirname(dir)) {
    for (const name of ["tsconfig.json", "jsconfig.json"]) {
      if (existsSync(join(dir, name))) {
        return `${join(dir, name)} is above the conformance fixtures and would own their files`;
      }
    }
  }
  const child = spawnSync(
    process.execPath,
    [join(testsDir, "tsconfig-conformance-oracle.mjs"), root],
    { encoding: "utf8", timeout: 60_000 },
  );
  let last;
  for (const line of child.stdout.split("\n").filter(Boolean)) {
    const message = JSON.parse(line);
    if (message.begin) {
      last = message.begin;
    } else {
      if (!oracle.has(message.scenario)) {
        oracle.set(message.scenario, new Map());
      }
      oracle.get(message.scenario).set(message.index, message);
    }
  }
  if (child.error || child.status !== 0) {
    const reason = child.error?.code === "ETIMEDOUT" ? "timed out" : `failed (${child.status})`;
    return `TypeScript ${reason} at ${last ?? "startup"}\n${child.stderr.slice(0, 2000)}`;
  }
}

/** The resolved path relative to the scenario, or `null` when resolution fails. */
function resolve(resolver, directory, check) {
  const result = resolver.resolveFileSync(join(directory, check.importer), check.specifier);
  return result.path ? relative(directory, result.path).replaceAll("\\", "/") : null;
}

/** The `todo` or `deviation` entry of `check` that applies to `mode` on this file system. */
function annotation(check, kind, mode) {
  const mark = check[kind];
  // A string, or an object with a reason, is a mark for every mode.
  const entry = typeof mark === "string" || mark?.reason !== undefined ? mark : mark?.[mode];
  if (entry === undefined) {
    return undefined;
  }
  const value = typeof entry === "string" ? { reason: entry } : entry;
  const applies =
    value.when === undefined ||
    value.when === (caseInsensitiveFs ? "case-insensitive-fs" : "case-sensitive-fs");
  return applies ? value : undefined;
}

const summary = { checks: 0, conform: 0, todo: [], deviation: [] };

describe.skipIf(process.env.WASI_TEST)("tsconfig conformance with TypeScript", () => {
  beforeAll(() => {
    oracleError = runOracle();
  }, 120_000);

  afterAll(() => {
    const lines = [
      `tsconfig conformance: ${summary.checks} checks, ${summary.conform} match TypeScript, ` +
        `${summary.todo.length} todo, ${summary.deviation.length} deliberate deviations`,
      ...summary.todo.map((line) => `  todo       ${line}`),
      ...summary.deviation.map((line) => `  deviation  ${line}`),
    ];
    console.log(lines.join("\n"));
  });

  test("TypeScript answered every check", () => {
    assert.isUndefined(oracleError, oracleError);
  });

  for (const scenario of scenarios) {
    test(scenario, () => {
      const directory = join(root, scenario);
      const { checks } = JSON.parse(readFileSync(join(directory, "conformance.json"), "utf8"));
      const plain = new ResolverFactory(OPTIONS);
      const failures = [];

      for (const mode of MODES) {
        const options = { ...OPTIONS, tsconfig: mode };
        // The answer must not depend on what the resolver looked up before: resolve each
        // check in a fresh resolver, then all of them in one resolver, in both orders.
        const forward = new ResolverFactory(options);
        const backward = new ResolverFactory(options);
        const results = checks.map((check) => ({
          fresh: resolve(new ResolverFactory(options), directory, check),
          forward: resolve(forward, directory, check),
        }));
        for (let index = checks.length - 1; index >= 0; index--) {
          results[index].backward = resolve(backward, directory, checks[index]);
        }

        for (const [index, check] of checks.entries()) {
          const name = `${scenario}: '${check.specifier}' from ${check.importer} [${mode}]`;
          const answer = oracle.get(scenario)?.get(index);
          if (!answer || answer.error) {
            failures.push(`${name}: ${answer?.error ?? "TypeScript gave no answer"}`);
            continue;
          }
          // Without an owner TypeScript applies no tsconfig, so neither may the resolver.
          const expected = answer.owner ? answer.resolved : resolve(plain, directory, check);
          const actual = results[index];
          const got = JSON.stringify(actual);
          const all = (value) => Object.values(actual).every((result) => result === value);
          const todo = annotation(check, "todo", mode);
          const deviation = annotation(check, "deviation", mode);
          summary.checks += 1;

          if (todo && deviation) {
            failures.push(`${name}: has both a todo and a deviation`);
          } else if (todo) {
            summary.todo.push(`${name}: ${todo.reason}`);
            if (all(expected)) {
              failures.push(`${name}: now matches TypeScript; delete the todo (${todo.reason})`);
            }
          } else if (deviation) {
            summary.deviation.push(`${name}: ${deviation.reason}`);
            if (deviation.resolved === expected) {
              failures.push(`${name}: TypeScript agrees with the deviation; delete it`);
            } else if (!all(deviation.resolved)) {
              failures.push(`${name}: deviation pins ${deviation.resolved}, got ${got}`);
            }
          } else if (all(expected)) {
            summary.conform += 1;
          } else {
            failures.push(
              `${name}: TypeScript resolves ${expected} (owner: ${answer.owner}), got ${got}`,
            );
          }
        }
      }

      assert.deepEqual(failures, []);
    });
  }
});
