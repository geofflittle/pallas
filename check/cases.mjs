// Compares what block-view.js reads from the endpoint with the grpcurl answers in check/expected.

export const cases = ["demo-205422", "subs-368793", "subs-783572", "certifying-146191", "tip", "stream-146188"];

const limit = () => ({ signal: AbortSignal.timeout(120_000) });

/** The bytes of base64 text. */
function fromBase64(text) {
  return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
}

/** Every leaf where two JSON values differ, with the leaves compared counted. */
export function differences(expected, actual, path, found) {
  if (expected !== null && typeof expected === "object") {
    if (actual === null || typeof actual !== "object" || Array.isArray(expected) !== Array.isArray(actual)) {
      found.push(`${path}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
      return 1;
    }
    const keys = new Set([...Object.keys(expected), ...Object.keys(actual)]);
    let leaves = 0;
    for (const key of keys) {
      if (!(key in expected) || !(key in actual)) {
        found.push(`${path}.${key}: present on one side only`);
        leaves += 1;
      } else {
        leaves += differences(expected[key], actual[key], `${path}.${key}`, found);
      }
    }
    return leaves;
  }
  if (expected !== actual) found.push(`${path}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
  return 1;
}

/** What block-view.js makes of the block a case names, in the shape check/expected.jq writes. */
async function blockCase(client, view, expected) {
  const ref = { slot: BigInt(expected.ref.slot), hash: fromBase64(expected.ref.hash) };
  const block = await view.fetchBlock(client, ref, limit());
  const summary = view.blockSummary(block);
  return {
    case: expected.case,
    ref: expected.ref,
    block: summary,
    subTransactions: view.subTransactions(block),
    announcer: summary.certificate === "certifies" ? await view.announcerOf(client, block, limit()) : null,
  };
}

/** The first FollowTip messages from the case's intersect, read as the page reads them. */
async function streamCase(client, view, expected) {
  const intersect = [{ slot: BigInt(expected.intersect.slot), hash: fromBase64(expected.intersect.hash) }];
  const events = [];
  for await (const response of client.followTip({ intersect }, limit())) {
    events.push(view.feedEvent(response));
    if (events.length === expected.events.length) break;
  }
  return { case: expected.case, intersect: expected.intersect, events };
}

/** Runs every case, logs one verdict line per case and a count line, and returns whether all agree. */
export async function runCases({ client, view, readExpected, log }) {
  let agreed = 0;
  for (const name of cases) {
    try {
      const expected = await readExpected(name);
      const actual = name.startsWith("stream-")
        ? await streamCase(client, view, expected)
        : await blockCase(client, view, expected);
      const found = [];
      const leaves = differences(expected, actual, name, found);
      if (found.length === 0) {
        agreed += 1;
        log(`agree ${name}: ${leaves} fields`);
      } else {
        log(`differ ${name}: ${found.length} of ${leaves} fields`);
        for (const line of found.slice(0, 10)) log(`  ${line}`);
      }
    } catch (error) {
      log(`fail ${name}: ${error.message}`);
    }
  }
  log(`check: ${agreed} of ${cases.length} cases agree`);
  return agreed === cases.length;
}
