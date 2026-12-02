// Asks TypeScript what it does for every check of every conformance scenario.
//
// Runs as a child process of `tsconfig-conformance.test.mjs`: TypeScript 7.0.2 never answers
// when a config has a circular `extends`, and a child process can be killed and reported
// instead of hanging the test run.
//
// usage:  node tsconfig-conformance-oracle.mjs <conformance fixtures directory>
// stdout: one JSON object per line
//           { "begin": "<scenario>#<check index>" }                     before each check
//           { "scenario", "index", "owner", "resolved" }                TypeScript's answer
//           { "scenario", "index", "error" }                            the scenario is broken
//         `owner` is the tsconfig TypeScript puts the importer in, `resolved` is what the
//         specifier resolves to there. Both are relative to the scenario directory, or `null`.

import { execFileSync, spawn } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative } from "node:path";
import { pathToFileURL } from "node:url";

import { API } from "typescript/unstable/sync";

const root = realpathSync.native(process.argv[2]);
const tsc = join(
  dirname(createRequire(import.meta.url).resolve("typescript/package.json")),
  "bin",
  "tsc",
);

/**
 * The language id of a file TypeScript can open, `undefined` for any other file. TypeScript
 * has no project for those, and 7.0.2 crashes when asked.
 */
function languageOf(file) {
  const match = /\.[cm]?([jt])s(x?)$/.exec(file);
  return match && `${match[1] === "t" ? "typescript" : "javascript"}${match[2] && "react"}`;
}

const print = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);

/** Path relative to `directory`, with `/` separators, comparable across platforms. */
function relativeTo(directory, path) {
  const real = existsSync(path) ? realpathSync.native(path) : path;
  return relative(directory, real).replaceAll("\\", "/");
}

/** `tsc -p <project> --traceResolution`, as a map from "importer\0specifier" to the result. */
const traces = new Map();
function trace(project) {
  let resolutions = traces.get(project);
  if (resolutions) {
    return resolutions;
  }
  let output;
  try {
    // `--listFilesOnly` builds the program, which is what resolves the imports, and stops
    // before type checking and emit. A composite or incremental project would still get a
    // `.tsbuildinfo` written next to its config, so both are switched off: nothing is written
    // into the fixture.
    output = execFileSync(
      process.execPath,
      [
        tsc,
        "-p",
        project,
        "--traceResolution",
        "--listFilesOnly",
        "--composite",
        "false",
        "--incremental",
        "false",
      ],
      { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] },
    );
  } catch (error) {
    // Config diagnostics (a missing `extends`, for example) exit non-zero with the trace intact.
    output = `${error.stdout ?? ""}`;
  }
  resolutions = new Map();
  let current;
  for (const line of output.split(/\r?\n/)) {
    let match = /^======== Resolving module '(.+)' from '(.+)'\. ========$/.exec(line);
    if (match) {
      current = `${realpathSync.native(match[2])}\0${match[1]}`;
      continue;
    }
    match =
      /^======== Module name '.+' was successfully resolved to '(.+?)'(?: with Package ID '.+')?\. ========$/.exec(
        line,
      );
    if (match && current) {
      resolutions.set(current, match[1]);
      current = undefined;
      continue;
    }
    if (current && /^======== Module name '.+' was not resolved\. ========$/.test(line)) {
      resolutions.set(current, null);
      current = undefined;
    }
  }
  traces.set(project, resolutions);
  return resolutions;
}

const api = new API({});

/**
 * What `specifier` maps to when it is an exact key of the project's `paths`, as TypeScript
 * parsed them.
 *
 * `tsc -p` builds an empty program for a project inside a reference cycle, so there is no
 * trace to read there. The scenarios observe ownership through an alias each project maps to
 * its own file, which this is enough to resolve.
 */
function resolveExactPath(project, specifier) {
  const { options } = api.parseConfigFile(project);
  const target = options.paths?.[specifier]?.[0];
  if (target === undefined) {
    return undefined;
  }
  const resolved = join(options.pathsBasePath ?? dirname(project), target);
  return existsSync(resolved) ? resolved : null;
}

/**
 * TypeScript's language server (`tsc --lsp`), spoken to over stdio.
 *
 * Which project a file belongs to is decided by the project service behind the language
 * server, for a file that is open in the editor. The API above has the same project service
 * but opens files as closed ones, and for those TypeScript does not look for a config above
 * the nearest one.
 */
const server = spawn(process.execPath, [tsc, "--lsp", "--stdio"], {
  stdio: ["pipe", "pipe", "inherit"],
});
const pending = new Map();
let lastRequest = 0;
let received = Buffer.alloc(0);

function send(message) {
  const body = Buffer.from(JSON.stringify({ jsonrpc: "2.0", ...message }));
  server.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);
  server.stdin.write(body);
}

function request(method, params) {
  return new Promise((resolve, reject) => {
    pending.set(++lastRequest, { resolve, reject });
    send({ id: lastRequest, method, params });
  });
}

server.stdout.on("data", (chunk) => {
  received = Buffer.concat([received, chunk]);
  for (;;) {
    const headerEnd = received.indexOf("\r\n\r\n");
    const length = Number(/Content-Length: (\d+)/i.exec(received.subarray(0, headerEnd))?.[1]);
    if (headerEnd === -1 || received.length < headerEnd + 4 + length) {
      return;
    }
    const message = JSON.parse(received.subarray(headerEnd + 4, headerEnd + 4 + length));
    received = received.subarray(headerEnd + 4 + length);
    if (message.method === undefined) {
      const { resolve, reject } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) {
        reject(new Error(message.error.message));
      } else {
        resolve(message.result);
      }
    } else if (message.id !== undefined) {
      // A request from the server (to register a file watcher, say): nothing to do.
      send({ id: message.id, result: null });
    }
  }
});
server.on("exit", () => {
  for (const { reject } of pending.values()) {
    reject(new Error("TypeScript's language server exited"));
  }
});

/** The config file of the project TypeScript puts `file` in when it is open in an editor. */
async function ownerOf(file) {
  const languageId = languageOf(file);
  if (!languageId) {
    return null;
  }
  const textDocument = { uri: pathToFileURL(file).href };
  send({
    method: "textDocument/didOpen",
    params: {
      textDocument: { ...textDocument, languageId, version: 1, text: readFileSync(file, "utf8") },
    },
  });
  // An empty path stands for the inferred project, which has no config.
  const { configFilePath } = await request("custom/projectInfo", { textDocument });
  send({ method: "textDocument/didClose", params: { textDocument } });
  return configFilePath || null;
}

try {
  await request("initialize", { processId: process.pid, rootUri: null, capabilities: {} });
  send({ method: "initialized", params: {} });

  const scenarios = readdirSync(root, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort();
  for (const scenario of scenarios) {
    const directory = join(root, scenario);
    const manifest = JSON.parse(readFileSync(join(directory, "conformance.json"), "utf8"));
    for (const [index, check] of manifest.checks.entries()) {
      print({ begin: `${scenario}#${index}` });
      const importer = join(directory, check.importer);
      if (!existsSync(importer)) {
        print({ scenario, index, error: `importer ${check.importer} does not exist` });
        continue;
      }
      const owner = check.program ? join(directory, check.program) : await ownerOf(importer);
      if (!owner) {
        print({ scenario, index, owner: null, resolved: null });
        continue;
      }
      let resolved = trace(owner).get(`${realpathSync.native(importer)}\0${check.specifier}`);
      if (resolved === undefined) {
        resolved = resolveExactPath(owner, check.specifier);
      }
      if (resolved === undefined) {
        print({
          scenario,
          index,
          error:
            `TypeScript did not resolve '${check.specifier}' from ${check.importer} in ` +
            `${relativeTo(directory, owner)}; the importer must contain that import`,
        });
        continue;
      }
      print({
        scenario,
        index,
        owner: relativeTo(directory, owner),
        resolved: resolved === null ? null : relativeTo(directory, resolved),
      });
    }
  }
} finally {
  api.close();
  server.kill();
}
