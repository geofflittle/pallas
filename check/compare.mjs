// Runs the check cases in node against the endpoint, with the npm builds of the packages the page loads.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { v1 } from "@utxorpc/spec";
import { createPromiseClient } from "@connectrpc/connect";
import { createGrpcWebTransport } from "@connectrpc/connect-web";
import { runCases } from "./cases.mjs";

const endpoint = process.argv[2] ?? "https://u5c.musashi.sundae.fi";
const client = createPromiseClient(
  v1.syncConnect.SyncService,
  createGrpcWebTransport({ baseUrl: endpoint, useBinaryFormat: true }),
);
const passed = await runCases({
  client,
  view: createRequire(import.meta.url)("../block-view.js"),
  readExpected: (name) => JSON.parse(readFileSync(new URL(`./expected/${name}.json`, import.meta.url), "utf8")),
  log: (line) => console.log(line),
});
process.exit(passed ? 0 : 1);
