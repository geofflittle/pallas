// The fields the demo page shows, read from utxorpc v1 messages.
(function (root, build) {
  if (typeof module === "object" && module.exports) module.exports = build();
  else root.blockView = build();
})(typeof self !== "undefined" ? self : this, function () {
  const digits = "0123456789abcdef";

  /** The lowercase hex text of a byte array. */
  function hex(bytes) {
    let text = "";
    for (const byte of bytes) text += digits[byte >> 4] + digits[byte & 15];
    return text;
  }

  /** The major type, argument and next offset of the CBOR item head at an offset. */
  function cborHead(bytes, at) {
    if (at >= bytes.length) throw new Error(`block bytes end at ${at}`);
    const major = bytes[at] >> 5;
    const info = bytes[at] & 31;
    if (info < 24) return { major, value: info, next: at + 1 };
    const width = { 24: 1, 25: 2, 26: 4, 27: 8 }[info];
    if (width === undefined) return { major, value: null, next: at + 1, info };
    if (at + width >= bytes.length) throw new Error(`block bytes end inside the head at ${at}`);
    let value = 0;
    for (let i = 1; i <= width; i++) value = value * 256 + bytes[at + i];
    return { major, value, next: at + 1 + width };
  }

  /** Reads a CBOR head at an offset and refuses any major type other than the one named. */
  function expectHead(bytes, at, major, what) {
    const head = cborHead(bytes, at);
    if (head.major !== major || head.value === null) {
      throw new Error(`block bytes hold no ${what} at offset ${at}`);
    }
    return head;
  }

  /** The block number, slot and previous block hash that a block's native bytes name in its header. */
  function headerLink(nativeBytes) {
    const outer = expectHead(nativeBytes, 0, 4, "era and block pair");
    if (outer.value !== 2) throw new Error("block bytes are not an era and block pair");
    const era = expectHead(nativeBytes, outer.next, 0, "era tag");
    if (era.value < 2) throw new Error(`era tag ${era.value} has no Shelley header`);
    const block = expectHead(nativeBytes, era.next, 4, "block");
    const header = expectHead(nativeBytes, block.next, 4, "header");
    const body = expectHead(nativeBytes, header.next, 4, "header body");
    const number = expectHead(nativeBytes, body.next, 0, "block number");
    const slot = expectHead(nativeBytes, number.next, 0, "slot");
    if (nativeBytes[slot.next] === 0xf6) {
      return { blockNumber: number.value, slot: slot.value, previous: null };
    }
    const previous = expectHead(nativeBytes, slot.next, 2, "previous block hash");
    if (previous.value !== 32) throw new Error(`previous block hash is ${previous.value} bytes`);
    return {
      blockNumber: number.value,
      slot: slot.value,
      previous: nativeBytes.slice(previous.next, previous.next + 32),
    };
  }

  /** The decimal text of a utxorpc BigInt, or null when the message holds no value. */
  function coinText(coin) {
    if (!coin) return null;
    const { case: kind, value } = coin.bigInt;
    if (kind === "int") return value.toString();
    if (kind === "bigUInt") return BigInt("0x" + (hex(value) || "0")).toString();
    if (kind === "bigNInt") return (-1n - BigInt("0x" + (hex(value) || "0"))).toString();
    return null;
  }

  /** The Cardano block of an AnyChainBlock, refusing a block of another chain. */
  function cardanoOf(anyBlock) {
    if (!anyBlock || anyBlock.chain.case !== "cardano") throw new Error("the reply holds no Cardano block");
    const block = anyBlock.chain.value;
    if (!block.header) throw new Error("the block has no header");
    return block;
  }

  /** The hash of a transaction's shared fields, refusing a transaction without them. */
  function txHash(tx) {
    if (!tx.common) throw new Error("a transaction has no common fields");
    return hex(tx.common.hash);
  }

  /** What the page shows of one block: identity, counts, and its Leios role. */
  function blockSummary(anyBlock) {
    const block = cardanoOf(anyBlock);
    const header = block.header;
    const txs = block.body ? block.body.tx : [];
    const headerFlag = header.bodyContainsLeiosCertificate;
    const bodyCertificate = Boolean(block.body && block.body.leiosCertificate);
    const certificate =
      headerFlag && bodyCertificate ? "certifies" : !headerFlag && !bodyCertificate ? "none" : "inconsistent";
    const announcement = header.endorserBlockAnnouncement
      ? {
          referencesHash: hex(header.endorserBlockAnnouncement.referencesHash),
          referencesSize: header.endorserBlockAnnouncement.referencesSize,
        }
      : null;
    const origin =
      certificate === "certifies"
        ? { endorser: txs.length, own: 0 }
        : certificate === "none"
          ? { endorser: 0, own: txs.length }
          : null;
    return {
      slot: header.slot.toString(),
      height: header.height.toString(),
      hash: hex(header.hash),
      txCount: txs.length,
      headerFlag,
      bodyCertificate,
      certificate,
      origin,
      announcement,
      firstTxHashes: txs.slice(0, 5).map(txHash),
    };
  }

  /** The transactions of a block that carry sub transactions, with each sub transaction's inputs. */
  function subTransactions(anyBlock) {
    const block = cardanoOf(anyBlock);
    const txs = block.body ? block.body.tx : [];
    return txs
      .filter((tx) => tx.subTransactions.length > 0)
      .map((tx) => ({
        tx: txHash(tx),
        subs: tx.subTransactions.map((sub) => ({
          hash: hex(sub.hash),
          inputs: sub.inputs.map((input) => ({
            txHash: hex(input.txHash),
            index: input.outputIndex,
            asOutput: input.asOutput
              ? { address: hex(input.asOutput.address), coin: coinText(input.asOutput.coin) }
              : null,
          })),
          outputCount: sub.outputs.length,
        })),
      }));
  }

  /** Fetches one block by a slot, hash or height reference, keeping only the named top level fields when given, and refuses a reply without one. */
  async function fetchBlock(client, ref, options, paths) {
    const reply = await client.fetchBlock(paths ? { ref, fieldMask: { paths } } : { ref }, options);
    if (!reply.block) throw new Error("the endpoint replied with no block");
    return reply.block;
  }

  /** The block whose endorser block a certifying block certifies, found through the parent hash in its bytes. */
  async function announcerOf(client, anyBlock, options) {
    const summary = blockSummary(anyBlock);
    const link = headerLink(anyBlock.nativeBytes);
    if (String(link.slot) !== summary.slot || String(link.blockNumber) !== summary.height) {
      throw new Error("the block bytes name a different slot or height than the header");
    }
    if (link.previous === null) throw new Error("the block names no parent");
    const parent = await fetchBlock(client, { hash: link.previous }, options);
    const announcer = blockSummary(parent);
    if (announcer.hash !== hex(link.previous)) {
      throw new Error(`asked for parent ${hex(link.previous)} and got ${announcer.hash}`);
    }
    return { previous: hex(link.previous), announcer };
  }

  /** One FollowTip message as the page shows it: a block applied or undone, or the point the stream starts from. */
  function feedEvent(response) {
    const { case: kind, value } = response.action;
    if (kind === "apply" || kind === "undo") return { kind, block: blockSummary(value) };
    if (kind === "reset") return { kind, slot: value.slot.toString(), hash: hex(value.hash) };
    throw new Error("a FollowTip message holds no action");
  }

  return { hex, headerLink, coinText, blockSummary, subTransactions, fetchBlock, announcerOf, feedEvent };
});
