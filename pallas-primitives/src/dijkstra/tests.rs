use super::{
    AccountBalanceInterval, AccountBalanceIntervals, Anchor, AuxiliaryData, Block, BlockBody,
    BlockTransaction, Certificate, Constr, CostModels, DRep, DatumOption, DirectDeposits,
    EbReferencesAnnouncement, EndorserBlock, GovAction, GovActionId, Guards, Header, HeaderBody,
    HeaderVersionInfo, LegacyTransactionOutput, LeiosCertificate, MempoolTransaction, Metadatum,
    Mint, NativeScript, NetworkId, NonEmptySet, OperationalCert, PlutusData, PositiveCoin,
    PostAlonzoAuxiliaryData, PostAlonzoTransactionOutput, ProposalProcedure, ProtocolParamUpdate,
    RationalNumber, RedeemerTag, Relay, RequiredTopLevelGuards, RewardAccount, ScriptRef, Set,
    SetArm, ShelleyMaAuxiliaryData, StakeCredential, SubTransaction, SubTransactionBody,
    TransactionBody, TransactionInput, TransactionOutput, Value, Vote, Voter, VotingProcedure,
    VotingProcedures, VrfCert, Withdrawals, WitnessSet,
};
use crate::flat_enum::{assert_reads_either_length_form, decode_all};
use crate::{BigInt, Nonce, NonceVariant};
use pallas_codec::minicbor;
use pallas_codec::utils::{Bytes, CborWrap, KeepRaw, Nullable};
use pallas_crypto::hash::{Hash, Hasher};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

type BlockWrapper<'b> = (u16, Block<'b>);

/// Provenance for these fixtures is in `test_data/dijkstra-fixtures.md`.
const TEST_BLOCKS: &[(&str, &str)] = &[
    (
        "dijkstra1",
        include_str!("../../../test_data/dijkstra1.block"),
    ),
    (
        "dijkstra2",
        include_str!("../../../test_data/dijkstra2.block"),
    ),
    (
        "dijkstra3",
        include_str!("../../../test_data/dijkstra3.block"),
    ),
    (
        "dijkstra4",
        include_str!("../../../test_data/dijkstra4.block"),
    ),
    (
        "dijkstra5",
        include_str!("../../../test_data/dijkstra5.block"),
    ),
    (
        "dijkstra6",
        include_str!("../../../test_data/dijkstra6.block"),
    ),
    (
        "dijkstra7",
        include_str!("../../../test_data/dijkstra7.block"),
    ),
    (
        "dijkstra8",
        include_str!("../../../test_data/dijkstra8.block"),
    ),
    (
        "dijkstra9",
        include_str!("../../../test_data/dijkstra9.block"),
    ),
    (
        "dijkstra10",
        include_str!("../../../test_data/dijkstra10.block"),
    ),
    (
        "dijkstra11",
        include_str!("../../../test_data/dijkstra11.block"),
    ),
    (
        "dijkstra12",
        include_str!("../../../test_data/dijkstra12.block"),
    ),
    (
        "dijkstra13",
        include_str!("../../../test_data/dijkstra13.block"),
    ),
    (
        "dijkstra14",
        include_str!("../../../test_data/dijkstra14.block"),
    ),
    (
        "dijkstra15",
        include_str!("../../../test_data/dijkstra15.block"),
    ),
    (
        "dijkstra-rc-2026w42-7",
        include_str!("../../../test_data/dijkstra-rc-2026w42-7.block"),
    ),
    (
        "dijkstra-rc-2026w42-11",
        include_str!("../../../test_data/dijkstra-rc-2026w42-11.block"),
    ),
];

/// Blocks from before the fork. Their bodies are the Conway five element
/// shape and their header bodies are already the twelve field Dijkstra one,
/// so the Dijkstra block type must refuse them on the body.
const PRE_FORK_BLOCKS: &[(&str, &str)] =
    &[("conway5", include_str!("../../../test_data/conway5.block"))];

/// Endorser block bodies and the number of transactions each names.
const ENDORSER_BLOCKS: &[(&str, &str, usize)] = &[
    (
        "dijkstra-eb1",
        include_str!("../../../test_data/dijkstra-eb1.ebbody"),
        1,
    ),
    (
        "dijkstra-eb2",
        include_str!("../../../test_data/dijkstra-eb2.ebbody"),
        30,
    ),
    (
        "dijkstra-17402",
        include_str!("../../../test_data/dijkstra-17402.ebbody"),
        244,
    ),
];

const WITH_TRANSACTIONS: usize = 1;

fn block_named(name: &str) -> &'static str {
    TEST_BLOCKS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no fixture named {name}"))
        .1
}

fn block_of(name: &str) -> Block<'static> {
    let bytes: &'static [u8] =
        Box::leak(hex::decode(block_named(name)).unwrap().into_boxed_slice());
    let (_, block): BlockWrapper<'static> = minicbor::decode(bytes)
        .unwrap_or_else(|e| panic!("{name} should decode as a Dijkstra block: {e:?}"));
    block
}

fn header_of(name: &str) -> Header<'static> {
    block_of(name).header.unwrap()
}

#[test]
fn block_isomorphic_decoding_encoding() {
    for (name, block_str) in TEST_BLOCKS.iter() {
        let bytes = hex::decode(block_str).unwrap_or_else(|_| panic!("bad block file {name}"));

        let block: BlockWrapper = minicbor::decode(&bytes)
            .unwrap_or_else(|e| panic!("error decoding cbor for file {name}: {e:?}"));

        let bytes2 = minicbor::to_vec(block)
            .unwrap_or_else(|e| panic!("error encoding block cbor for file {name}: {e:?}"));

        let first_diff = bytes
            .iter()
            .zip(bytes2.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(bytes.len().min(bytes2.len()));

        assert!(
            bytes.eq(&bytes2),
            "{name}: re-encoded bytes didn't match original, in {} out {}, first difference at byte {first_diff}\n  orig {}\n  ours {}",
            bytes.len(),
            bytes2.len(),
            hex::encode(&bytes[first_diff.saturating_sub(8)..(first_diff + 24).min(bytes.len())]),
            hex::encode(&bytes2[first_diff.saturating_sub(8)..(first_diff + 24).min(bytes2.len())]),
        );
    }
}

#[test]
fn endorser_block_isomorphic_decoding_encoding() {
    for (name, body_str, transactions) in ENDORSER_BLOCKS.iter() {
        let bytes = hex::decode(body_str).unwrap_or_else(|_| panic!("bad body file {name}"));

        let block: EndorserBlock = minicbor::decode(&bytes)
            .unwrap_or_else(|e| panic!("error decoding cbor for file {name}: {e:?}"));
        assert_eq!(block.len(), *transactions, "{name}: transaction count");

        assert_eq!(
            hex::encode(minicbor::to_vec(&block).unwrap()),
            hex::encode(&bytes),
            "{name}: re-encoded bytes didn't match original"
        );
    }
}

/// `Block::header` is a `KeepRaw` and re-emits the bytes it was decoded from,
/// so the block round trip cannot catch a wrong header. This re-encodes the
/// header through its own type, which is what exercises the field count.
#[test]
fn header_isomorphic_decoding_encoding() {
    for (name, block_str) in TEST_BLOCKS.iter() {
        let bytes = hex::decode(block_str).unwrap();
        let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();

        let raw = block.header.raw_cbor();
        let reencoded = minicbor::to_vec(block.header.clone().unwrap()).unwrap();

        assert_eq!(
            hex::encode(raw),
            hex::encode(&reencoded),
            "{name}: header re-encoded through its own type did not match the wire bytes"
        );
    }
}

/// The transaction level twin of the header test. A `KeepRaw` replays the
/// bytes it read, so a map key the model has no field for is skipped in and
/// replayed out, and only re-encoding through each type catches that.
#[test]
fn transaction_payloads_reencode_to_their_wire_bytes() {
    let mut bodies = 0usize;
    let mut witness_sets = 0usize;
    let mut auxiliary_data = 0usize;

    for (name, block_str) in TEST_BLOCKS.iter() {
        let bytes = hex::decode(block_str).unwrap();
        let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();

        for (i, tx) in block.block_body.transactions.iter().enumerate() {
            assert_eq!(
                hex::encode(minicbor::to_vec(tx.transaction_body.clone().unwrap()).unwrap()),
                hex::encode(tx.transaction_body.raw_cbor()),
                "{name} transaction {i}: the body re-encoded through its own type did not match the wire bytes"
            );
            bodies += 1;

            assert_eq!(
                hex::encode(minicbor::to_vec(tx.transaction_witness_set.clone().unwrap()).unwrap()),
                hex::encode(tx.transaction_witness_set.raw_cbor()),
                "{name} transaction {i}: the witness set re-encoded through its own type did not match the wire bytes"
            );
            witness_sets += 1;

            if let crate::Nullable::Some(aux) = &tx.auxiliary_data {
                assert_eq!(
                    hex::encode(minicbor::to_vec(aux.clone().unwrap()).unwrap()),
                    hex::encode(aux.raw_cbor()),
                    "{name} transaction {i}: the auxiliary data re-encoded through its own type did not match the wire bytes"
                );
                auxiliary_data += 1;
            }
        }
    }

    assert_eq!(
        (bodies, witness_sets, auxiliary_data),
        (46, 46, 5),
        "the fixtures should carry forty six transactions, each with a body and a witness set, five of them with auxiliary data"
    );
}

const INDEFINITE_BYTES_TXS: &[(&str, &str, &str, usize, &str, &str)] = &[
    (
        "dijkstra-indef-bytes1",
        include_str!("../../../test_data/dijkstra-indef-bytes1.tx"),
        "943a88c97f86522b2cda39d1d6bd076ea51a696e5ad41c41e4c6d38ce8f7dd50",
        11,
        "e040142528145d15aeea4834e948b87030a94ed33cdf3f7fff0364cf84a2408a",
        "00b44447f25f59bf23280d29fdea97f4e341e0bcd1d407ce80a8f11ede1ec80930158084eb5c735fd9bfb1ec53b8b5001c4b39d32c116b4921",
    ),
    (
        "dijkstra-indef-bytes2",
        include_str!("../../../test_data/dijkstra-indef-bytes2.tx"),
        "b026c42a9cf28aff7ce8624487f4d2b8f45df93454ac0ea2842408c1673cce5c",
        7,
        "943a88c97f86522b2cda39d1d6bd076ea51a696e5ad41c41e4c6d38ce8f7dd50",
        "00b44447f25f59bf23280d29fdea97f4e341e0bcd1d407ce80a8f11ede1ec80930158084eb5c735fd9bfb1ec53b8b5001c4b39d32c116b4921",
    ),
];

#[test]
fn transactions_with_indefinite_length_byte_strings_decode_and_keep_their_ids() {
    for (name, tx_hex, id, indefinite, input_id, address) in INDEFINITE_BYTES_TXS {
        let bytes = hex::decode(tx_hex).unwrap();

        let tx: MempoolTransaction = minicbor::decode(&bytes)
            .unwrap_or_else(|e| panic!("{name} should decode as a mempool transaction: {e:?}"));

        let input = tx.transaction_body.inputs.first().unwrap();
        assert_eq!(
            hex::encode(input.transaction_id),
            *input_id,
            "{name}: the first input id should be its chunks joined in order"
        );

        let Some(TransactionOutput::Legacy(output)) = tx.transaction_body.outputs.first() else {
            panic!("{name}: the first output should be in the array form");
        };
        assert_eq!(
            hex::encode(&*output.address),
            *address,
            "{name}: the first output address should be its chunks joined in order"
        );

        let body = tx.transaction_body.raw_cbor();
        let begins = minicbor::decode::Tokenizer::new(body)
            .filter(|token| matches!(token, Ok(minicbor::data::Token::BeginBytes)))
            .count();
        assert_eq!(
            begins, *indefinite,
            "{name}: the body should hold {indefinite} indefinite length byte strings"
        );

        assert_eq!(
            hex::encode(pallas_crypto::hash::Hasher::<256>::hash(body)),
            *id,
            "{name}: the id is the hash of the body bytes as read"
        );

        assert_eq!(
            hex::encode(minicbor::to_vec(&tx).unwrap()),
            *tx_hex,
            "{name}: the transaction should re-encode to the bytes it was read from"
        );
    }
}

/// Musashi headers, provenance in `test_data/dijkstra-fixtures.md`.
const MUSASHI_HEADERS: &[(&str, &str)] = &[
    (
        "musashi-9727",
        include_str!("../../../test_data/musashi-9727.header"),
    ),
    (
        "musashi-11726",
        include_str!("../../../test_data/musashi-11726.header"),
    ),
    (
        "musashi-12504",
        include_str!("../../../test_data/musashi-12504.header"),
    ),
    (
        "musashi-13449",
        include_str!("../../../test_data/musashi-13449.header"),
    ),
];

/// The node's reading of each header in a readings file, as the CBOR of each column, by header name.
fn header_readings(
    file: &'static str,
) -> BTreeMap<&'static str, BTreeMap<&'static str, &'static str>> {
    let mut lines = file.lines();
    let columns = lines
        .next()
        .unwrap_or_default()
        .split(' ')
        .collect::<Vec<_>>();
    lines
        .map(|line| {
            let fields = line.split(' ').collect::<Vec<_>>();
            assert_eq!(
                fields.len(),
                columns.len(),
                "{}: a field for each column",
                fields[0]
            );
            (
                fields[0],
                columns[1..]
                    .iter()
                    .copied()
                    .zip(fields[1..].iter().copied())
                    .collect(),
            )
        })
        .collect()
}

/// The CBOR of a value, as lowercase hex.
fn cbor_hex<T: minicbor::Encode<()>>(value: &T) -> String {
    hex::encode(minicbor::to_vec(value).unwrap())
}

/// The ledger's leader value, the natural number whose big endian bytes are a leader output.
fn leader_value(output: &[u8; 32]) -> BigInt {
    let start = output
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or(output.len());
    BigInt::BigUInt(output[start..].to_vec().into())
}

/// The ledger's nonce value, the Blake2b-256 of a nonce output.
fn nonce_value(output: &[u8]) -> Nonce {
    Nonce {
        variant: NonceVariant::Nonce,
        hash: Some(Hasher::<256>::hash(output)),
    }
}

#[test]
fn dijkstra_headers_read_as_the_node_reads_them() {
    let readings = header_readings(include_str!(
        "../../../test_data/musashi-header-readings.txt"
    ));
    let headers = MUSASHI_HEADERS
        .iter()
        .map(|(name, header_hex)| (*name, hex::decode(header_hex).unwrap()))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        readings.keys().collect::<Vec<_>>(),
        headers.keys().collect::<Vec<_>>(),
        "a reading for each header"
    );

    for (name, bytes) in &headers {
        let header: KeepRaw<Header> = minicbor::decode(bytes)
            .unwrap_or_else(|e| panic!("{name} should decode as a Dijkstra header: {e}"));
        let Header {
            header_body,
            body_signature,
        } = &*header;
        let HeaderBody {
            block_number,
            slot,
            prev_hash,
            issuer_vkey,
            vrf_vkey,
            vrf_result: VrfCert(vrf_output, vrf_proof),
            block_body_size,
            block_body_hash,
            operational_cert:
                OperationalCert {
                    operational_cert_hot_vkey,
                    operational_cert_sequence_number,
                    operational_cert_kes_period,
                    operational_cert_sigma,
                },
            header_version_info,
            block_body_contains_leios_cert,
            eb_references_announcement,
        } = &**header_body;
        let values = vec![
            (
                "leader_vrf_output()",
                "leader_value",
                cbor_hex(&leader_value(
                    &header_body.leader_vrf_output().try_into().unwrap_or_else(
                        |output: Vec<u8>| {
                            panic!("{name}: leader_vrf_output() of {} bytes", output.len())
                        },
                    ),
                )),
            ),
            (
                "nonce_vrf_output()",
                "nonce_value",
                cbor_hex(&nonce_value(&header_body.nonce_vrf_output())),
            ),
            ("block_number", "block_no", cbor_hex(block_number)),
            ("slot", "slot", cbor_hex(slot)),
            ("prev_hash", "prev", cbor_hex(prev_hash)),
            ("issuer_vkey", "issuer_vk", cbor_hex(issuer_vkey)),
            ("vrf_vkey", "vrf_vk", cbor_hex(vrf_vkey)),
            ("vrf_result output", "vrf_output", cbor_hex(vrf_output)),
            ("vrf_result proof", "vrf_proof", cbor_hex(vrf_proof)),
            ("block_body_size", "body_size", cbor_hex(block_body_size)),
            ("block_body_hash", "body_hash", cbor_hex(block_body_hash)),
            (
                "operational_cert_hot_vkey",
                "ocert_hot_vk",
                cbor_hex(operational_cert_hot_vkey),
            ),
            (
                "operational_cert_sequence_number",
                "ocert_n",
                cbor_hex(operational_cert_sequence_number),
            ),
            (
                "operational_cert_kes_period",
                "ocert_kes_period",
                cbor_hex(operational_cert_kes_period),
            ),
            (
                "operational_cert_sigma",
                "ocert_sigma",
                cbor_hex(operational_cert_sigma),
            ),
            (
                "header_version_info",
                "version",
                cbor_hex(header_version_info),
            ),
            (
                "block_body_contains_leios_cert",
                "leios_cert",
                cbor_hex(block_body_contains_leios_cert),
            ),
            (
                "eb_references_announcement",
                "eb",
                cbor_hex(eb_references_announcement),
            ),
            ("body_signature", "sig", cbor_hex(body_signature)),
        ];

        let reading = &readings[name];
        assert_eq!(
            values
                .iter()
                .map(|(_, column, _)| *column)
                .collect::<BTreeSet<_>>(),
            reading
                .keys()
                .copied()
                .filter(|column| *column != "hash")
                .collect(),
            "{name}: each column of the reading but the header hash, which pallas-traverse computes, is compared"
        );
        for (accessor, column, pallas) in values {
            assert_eq!(pallas, reading[column], "{name}: {accessor}");
        }
    }
}

/// Transactions holding a PlutusV4 witness script, in their own witness set or a sub transaction's.
const V4_WITNESS_TXS: &[(&str, &str)] = &[
    (
        "dijkstra-v4-witness",
        include_str!("../../../test_data/dijkstra-v4-witness.tx"),
    ),
    (
        "dijkstra-v4-sub-witness",
        include_str!("../../../test_data/dijkstra-v4-sub-witness.tx"),
    ),
];

/// The keys of a CBOR map, in ascending order.
fn map_keys(cbor: &[u8]) -> Vec<u64> {
    let mut d = minicbor::Decoder::new(cbor);
    let n = d.map().unwrap().unwrap();
    let mut keys: Vec<u64> = (0..n)
        .map(|_| {
            let key = d.u64().unwrap();
            d.skip().unwrap();
            key
        })
        .collect();
    keys.sort();
    keys
}

/// The node writes key 8 ahead of key 5, so the test compares keys.
#[test]
fn a_witness_set_holding_a_plutus_v4_script_keeps_every_key_on_reencode() {
    let mut witness_sets = 0usize;
    let mut mismatched = Vec::new();

    for (name, tx_str) in V4_WITNESS_TXS {
        let bytes = hex::decode(tx_str).unwrap();
        let tx: BlockTransaction = minicbor::decode(&bytes).unwrap();
        let subs = tx
            .transaction_body
            .sub_transactions
            .iter()
            .flat_map(|x| x.iter())
            .map(|x| &x.transaction_witness_set);

        for (i, wits) in std::iter::once(&tx.transaction_witness_set)
            .chain(subs)
            .enumerate()
        {
            let wire = map_keys(wits.raw_cbor());
            let encoded = map_keys(&minicbor::to_vec(wits.clone().unwrap()).unwrap());
            if encoded != wire {
                mismatched.push((*name, i, wire, encoded));
            }
            witness_sets += 1;
        }
    }

    assert_eq!(witness_sets, 4, "two transactions and two sub transactions");
    assert_eq!(
        mismatched,
        vec![],
        "these witness sets lost or gained a key on re-encode"
    );
}

/// Run over an empty tail and a populated one, because an empty tail is two
/// bytes and a length check could match that by accident.
#[test]
fn dijkstra_header_is_not_a_babbage_header() {
    for name in ["dijkstra1", "dijkstra8"] {
        let bytes = hex::decode(block_named(name)).unwrap();
        let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();
        let raw = block.header.raw_cbor();

        let as_babbage: crate::babbage::Header =
            minicbor::decode(raw).expect("babbage decoder accepts a dijkstra header");
        let babbage_bytes = minicbor::to_vec(&as_babbage).unwrap();
        assert!(
            babbage_bytes.len() < raw.len(),
            "{name}: expected the babbage header type to silently drop the leios fields"
        );

        let as_dijkstra: Header = minicbor::decode(raw).unwrap();

        let leios_tail = minicbor::to_vec(as_dijkstra.header_body.block_body_contains_leios_cert)
            .unwrap()
            .len()
            + minicbor::to_vec(&as_dijkstra.header_body.eb_references_announcement)
                .unwrap()
                .len();
        assert_eq!(
            raw.len() - babbage_bytes.len(),
            leios_tail,
            "{name}: the dropped tail should be exactly block_body_contains_leios_cert plus eb_references_announcement"
        );

        assert_eq!(minicbor::to_vec(&as_dijkstra).unwrap(), raw);
    }

    let empty: Header = header_of("dijkstra1");
    assert!(!empty.header_body.block_body_contains_leios_cert);
    assert!(matches!(
        empty.header_body.eb_references_announcement,
        crate::Nullable::Null
    ));

    let populated: Header = header_of("dijkstra8");
    assert!(populated.header_body.block_body_contains_leios_cert);
    assert!(matches!(
        populated.header_body.eb_references_announcement,
        crate::Nullable::Some(_)
    ));

    let width = |h: &Header| {
        minicbor::to_vec(&h.header_body.eb_references_announcement)
            .unwrap()
            .len()
    };
    assert_eq!(width(&empty), 1, "a nil announcement is one byte");
    assert!(
        width(&populated) > 32,
        "an announcement carrying a 32 byte hash cannot fit in {} bytes",
        width(&populated)
    );
}

/// The refusal is the block body's, not the header's, so both halves are
/// asserted: a refusal that fired at the header would be a different fact.
#[test]
fn pre_fork_blocks_are_refused_as_dijkstra_blocks() {
    for (name, block_str) in PRE_FORK_BLOCKS.iter() {
        let bytes = hex::decode(block_str).unwrap();

        let decoded: Result<BlockWrapper, _> = minicbor::decode(&bytes);
        assert!(
            decoded.is_err(),
            "{name} is a pre fork block and must not decode as a Dijkstra one"
        );

        // Conway's type reads it, so the refusal above is about the era and not a damaged fixture.
        let (_, conway): (u16, crate::conway::Block) = minicbor::decode(&bytes)
            .unwrap_or_else(|e| panic!("{name} should decode as a Conway block: {e:?}"));
        let raw_header = conway.header.raw_cbor();

        let through_conway = minicbor::to_vec(conway.header.clone().unwrap()).unwrap();
        assert!(
            through_conway.len() < raw_header.len(),
            "{name}: Conway's ten field header body should drop the Leios tail, raw {} re-encoded {}",
            raw_header.len(),
            through_conway.len()
        );

        let as_dijkstra: Header = minicbor::decode(raw_header).unwrap_or_else(|e| {
            panic!("{name}: a pre fork header on this chain is already twelve fields: {e:?}")
        });
        assert_eq!(
            minicbor::to_vec(&as_dijkstra).unwrap(),
            raw_header,
            "{name}: the Dijkstra header type should give every byte back"
        );
    }
}

/// Neither form may decode as the other, or a closure would carry a verdict nobody issued.
#[test]
fn a_block_transaction_is_not_a_mempool_transaction() {
    let bytes = hex::decode(TEST_BLOCKS[WITH_TRANSACTIONS].1).unwrap();
    let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();

    let tx = block
        .block_body
        .transactions
        .first()
        .expect("this fixture must carry at least one transaction");

    let four = minicbor::to_vec(tx).unwrap();
    let back: BlockTransaction = minicbor::decode(&four).unwrap();
    assert_eq!(&back, tx);

    let as_mempool: Result<MempoolTransaction, _> = minicbor::decode(&four);
    assert!(
        as_mempool.is_err(),
        "a block transaction must not decode as a mempool transaction"
    );

    let three = minicbor::to_vec(tx.to_mempool_transaction()).unwrap();
    let round: MempoolTransaction = minicbor::decode(&three).unwrap();
    assert!(!round.is_valid_supplied);
    assert_eq!(
        four.len() - three.len(),
        minicbor::to_vec(tx.success).unwrap().len(),
        "the two forms should differ by the flag and nothing else"
    );

    let as_block: Result<BlockTransaction, _> = minicbor::decode(&three);
    assert!(
        as_block.is_err(),
        "a mempool transaction must not decode as a block transaction"
    );
}

/// A valid block transaction comes back byte for byte from a round trip through
/// the mempool form.
#[test]
fn a_mempool_transaction_becomes_a_valid_block_transaction() {
    let bytes = hex::decode(TEST_BLOCKS[WITH_TRANSACTIONS].1).unwrap();
    let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();

    let tx = block
        .block_body
        .transactions
        .first()
        .expect("this fixture must carry at least one transaction");

    let three = minicbor::to_vec(tx.to_mempool_transaction()).unwrap();
    let mempool: MempoolTransaction = minicbor::decode(&three).unwrap();

    let rebuilt = BlockTransaction::from(mempool.clone());
    assert!(rebuilt.success, "the mempool form admits no other verdict");

    let spelled_out = MempoolTransaction {
        is_valid_supplied: true,
        ..mempool
    };
    assert_eq!(
        BlockTransaction::from(spelled_out),
        rebuilt,
        "a `true` written out means what the three element form means"
    );
    assert_eq!(&rebuilt, tx, "nothing but the flag was restored");
    assert_eq!(
        minicbor::to_vec(&rebuilt).unwrap(),
        minicbor::to_vec(tx).unwrap(),
        "the round trip is byte for byte"
    );

    let four = minicbor::to_vec(&rebuilt).unwrap();
    let round: Result<MempoolTransaction, _> = minicbor::decode(&four);
    assert!(
        round.is_err(),
        "the rebuilt transaction must no longer read as a mempool one"
    );
}

/// Heap addresses of an input, a vkey witness and a metadata label, which a
/// move leaves unchanged.
fn heap_addresses(
    body: &TransactionBody,
    witnesses: &WitnessSet,
    auxiliary_data: &Nullable<KeepRaw<AuxiliaryData>>,
) -> [usize; 3] {
    let input = body.inputs.first().expect("a transaction spends an input");
    let vkey = witnesses
        .vkeywitness
        .as_ref()
        .and_then(|w| w.first())
        .expect("the fixture transaction is signed");
    let label = match auxiliary_data {
        Nullable::Some(aux) => match &**aux {
            AuxiliaryData::PostAlonzo(aux) => aux.metadata.as_ref().and_then(|m| m.keys().next()),
            _ => None,
        },
        _ => None,
    }
    .expect("the fixture transaction carries metadata");

    [
        input as *const _ as usize,
        vkey as *const _ as usize,
        label as *const _ as usize,
    ]
}

#[test]
fn a_mempool_transaction_is_moved_into_its_block_form() {
    let bytes = hex::decode(block_named("dijkstra4")).unwrap();
    let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();

    let tx = block
        .block_body
        .transactions
        .first()
        .expect("dijkstra4 carries a transaction");

    let three = minicbor::to_vec(tx.to_mempool_transaction()).unwrap();
    let mempool: MempoolTransaction = minicbor::decode(&three).unwrap();

    let before = heap_addresses(
        &mempool.transaction_body,
        &mempool.transaction_witness_set,
        &mempool.auxiliary_data,
    );
    let rebuilt = BlockTransaction::from(mempool);
    let after = heap_addresses(
        &rebuilt.transaction_body,
        &rebuilt.transaction_witness_set,
        &rebuilt.auxiliary_data,
    );

    assert_eq!(
        after, before,
        "the body, witness set and auxiliary data must keep their allocations"
    );
}

const DEFS_CDDL: &str = include_str!("defs.cddl");
const MODEL_RS: &str = include_str!("model.rs");
const TESTS_RS: &str = include_str!("tests.rs");

/// The leios-fetch messages of the vendored cardano-blueprint, the second source this module cites.
#[cfg(feature = "blueprint")]
const LEIOS_FETCH_CDDL: &str =
    include_str!("../../../cardano-blueprint/src/network/node-to-node/leios-fetch/messages.cddl");

/// Rules this module cites that the leios-fetch messages define.
const LEIOS_FETCH_RULES: &[&str] = &["endorser_block"];

/// Rules the vendored revision does not define, because the ledger deleted or
/// renamed each one. A resync that brings one back fails the test below.
const ABSENT_RULES: &[&str] = &[
    // Deleted outright along with the block body's index set.
    "invalid_transactions",
    "transaction_index",
    // Renamed to `block_transaction`.
    "transaction",
    // Renamed to `mempool_transaction`.
    "transaction_mempool",
    // Renamed to `eb_announcement`, then to `eb_references_announcement`.
    "leios_announcement",
    "eb_announcement",
    // Renamed to `bls_key`.
    "leios_key",
    // Deleted with `redeemers`' array arm.
    "redeemer",
    // Widened into `guards` at the same key.
    "required_signers",
    // Dropped certificate variants 0 and 1.
    "account_registration_cert",
    "account_unregistration_cert",
    // Renamed to `guardrails_script_hash`.
    "policy_hash",
];

/// Backticked names in this module's doc comments that are not CDDL rules:
/// field names inside a quoted rule, prelude types, and CBOR literals.
const NOT_RULES: &[&str] = &[
    // Prelude types and control operators.
    "bool",
    "bytes",
    "cbor",
    "nil",
    "size",
    "uint",
    // The generic parameter of the three set rules, not a rule itself.
    "a0",
    // Field names inside a quoted rule body.
    "block_body_contains_leios_cert",
    "bls_possession_proof",
    "bls_pubkey",
    "body_signature",
    "deposit",
    "eb_hash",
    "eb_size",
    "highest_supported_major_version",
    "is_valid",
    "pledge",
    "self_reported_software_tag",
    "signers",
    "success",
    "ttl",
    // Values rather than rules.
    "false",
    "guarding",
    "true",
    // Parameters of the scan below, named in their own doc comments.
    "name",
    "text",
];

/// True when the CDDL `text` defines `name` as a rule, not merely mentions it.
fn defines_rule(text: &str, name: &str) -> bool {
    text.lines().any(|line| {
        line.strip_prefix(name).is_some_and(|rest| {
            let rest = rest.trim_start();
            // A plain rule is `name =`, a generic one is `name<a0> =`.
            rest.starts_with('=') || rest.starts_with('<')
        })
    })
}

/// Every snake case word in `text`. A word with an upper case letter is a
/// Rust name and never a CDDL rule.
fn snake_words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| {
            word.starts_with(|c: char| c.is_ascii_lowercase())
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
        .map(str::to_string)
        .collect()
}

/// The rule a backticked span cites: a bare rule name, or a quoted
/// definition `name = ...`. Anything else in backticks is prose.
fn rule_citation(span: &str) -> Option<(String, &str)> {
    let name: String = span
        .chars()
        .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
        .collect();
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        return None;
    }

    let mut rest = span[name.len()..].trim_start();
    if let Some(after) = rest.strip_prefix('<') {
        rest = after.split_once('>')?.1.trim_start();
    }

    match rest.strip_prefix('=') {
        Some(body) => Some((name, body)),
        None if rest.is_empty() => Some((name, "")),
        None => None,
    }
}

/// Every rule citation in this module's doc comments, as the rule name and
/// the quoted text after its `=`. Both files are scanned, because a doc
/// comment in either one can cite a rule.
fn citations() -> Vec<(String, String)> {
    let mut found = Vec::new();

    for line in MODEL_RS.lines().chain(TESTS_RS.lines()) {
        let line = line.trim_start();
        if !(line.starts_with("///") || line.starts_with("//!")) {
            continue;
        }
        assert!(
            line.matches('`').count() % 2 == 0,
            "a doc comment opens a backtick it does not close, so the scan below cannot tell quoted text from prose: {line}"
        );

        for (i, span) in line.split('`').enumerate() {
            // Even indices are the prose between the quoted spans.
            if i % 2 == 0 {
                continue;
            }
            if let Some((name, body)) = rule_citation(span) {
                found.push((name, body.to_string()));
            }
        }
    }

    found
}

/// Every CDDL rule this module's doc comments cite.
fn cited_rules() -> std::collections::BTreeSet<String> {
    let mut cited = std::collections::BTreeSet::new();

    for (name, body) in citations() {
        // A leios-fetch rule's body names leios-fetch rules, so only the rule's name is added.
        if !LEIOS_FETCH_RULES.contains(&name.as_str()) {
            cited.extend(snake_words(&body));
        }
        cited.insert(name);
    }

    cited
}

/// Every citation has to land in exactly one of four places: a rule the
/// vendored file defines, a rule on the leios-fetch list, a rule the ledger
/// removed, or a name that is not one.
#[test]
fn every_cited_rule_matches_the_vendored_cddl() {
    let cited = cited_rules();

    // Every assertion below is satisfied by a scan that returns nothing.
    for expected in [
        "block",
        "block_body",
        "block_transaction",
        "certificate",
        "endorser_block",
        "guards",
        "header_body",
        "protocol_param_update",
        "transaction_body",
        "transaction_witness_set",
    ] {
        assert!(
            cited.contains(expected),
            "the citation scan did not find `{expected}`, which this module models and cites"
        );
    }
    assert!(
        cited.len() >= 60,
        "the citation scan found only {} names, far fewer than the module cites",
        cited.len()
    );

    let unaccounted: Vec<&str> = cited
        .iter()
        .map(String::as_str)
        .filter(|name| {
            !defines_rule(DEFS_CDDL, name)
                && !LEIOS_FETCH_RULES.contains(name)
                && !ABSENT_RULES.contains(name)
                && !NOT_RULES.contains(name)
        })
        .collect();
    assert!(
        unaccounted.is_empty(),
        "a doc comment cites {unaccounted:?}, which defs.cddl does not define and no list accounts for"
    );

    let doubled: Vec<&str> = LEIOS_FETCH_RULES
        .iter()
        .copied()
        .filter(|name| defines_rule(DEFS_CDDL, name))
        .collect();
    assert!(
        doubled.is_empty(),
        "defs.cddl defines {doubled:?}, so they belong to it rather than to the leios-fetch list"
    );

    let resurrected: Vec<&str> = ABSENT_RULES
        .iter()
        .copied()
        .filter(|name| defines_rule(DEFS_CDDL, name))
        .collect();
    assert!(
        resurrected.is_empty(),
        "defs.cddl defines {resurrected:?}, which this module models as removed or renamed"
    );

    let parked: Vec<&str> = NOT_RULES
        .iter()
        .copied()
        .filter(|name| defines_rule(DEFS_CDDL, name))
        .collect();
    assert!(
        parked.is_empty(),
        "defs.cddl defines {parked:?}, so they are rules and do not belong on the not-a-rule list"
    );

    let stale: Vec<&str> = NOT_RULES
        .iter()
        .chain(LEIOS_FETCH_RULES)
        .copied()
        .filter(|name| !cited.contains(*name))
        .collect();
    assert!(
        stale.is_empty(),
        "no doc comment names {stale:?} any more, so a list has entries nothing needs"
    );

    // No list above can pass by the predicate always agreeing.
    assert!(defines_rule(DEFS_CDDL, "block_body"));
    assert!(!defines_rule(DEFS_CDDL, "block_bod"));
    assert!(!defines_rule(DEFS_CDDL, "no_such_rule_exists"));
}

#[cfg(feature = "blueprint")]
#[test]
fn every_leios_fetch_citation_matches_the_leios_fetch_messages() {
    let unsourced: Vec<&str> = LEIOS_FETCH_RULES
        .iter()
        .copied()
        .filter(|name| !defines_rule(LEIOS_FETCH_CDDL, name))
        .collect();
    assert!(
        unsourced.is_empty(),
        "the leios-fetch messages do not define {unsourced:?}, so they do not belong on its list"
    );

    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let quoted: Vec<String> = citations()
        .into_iter()
        .filter(|(name, body)| LEIOS_FETCH_RULES.contains(&name.as_str()) && !body.is_empty())
        .map(|(name, body)| words(&format!("{name} ={body}")))
        .collect();
    for rule in LEIOS_FETCH_RULES {
        assert!(
            quoted
                .iter()
                .any(|quote| quote.starts_with(&format!("{rule} ="))),
            "no doc comment quotes `{rule}`, so nothing checks its text against the leios-fetch messages"
        );
    }
    for quote in &quoted {
        assert!(
            LEIOS_FETCH_CDDL.lines().any(|line| words(line) == *quote),
            "a doc comment quotes `{quote}`, which is no line of the leios-fetch messages"
        );
    }

    // The list cannot pass by the predicate always agreeing.
    assert!(defines_rule(LEIOS_FETCH_CDDL, "endorser_block"));
    assert!(!defines_rule(LEIOS_FETCH_CDDL, "block_body"));
}

const BABBAGE_MODEL_RS: &str = include_str!("../babbage/model.rs");

/// The text of the CDDL rule `name` in `text`, from its name to the next blank line, with comments removed.
fn rule_text(text: &str, name: &str) -> Option<String> {
    let mut lines = text.lines().skip_while(|line| {
        !line
            .strip_prefix(name)
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    });
    let first = lines.next()?;
    Some(
        std::iter::once(first)
            .chain(lines.take_while(|line| !line.trim().is_empty()))
            .map(|line| line.split(';').next().unwrap_or_default())
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// The entries of the CDDL array rule `name` in `text`, in order, as each one's member name, if it has one, and its type.
fn rule_entries(text: &str, name: &str) -> Option<Vec<(Option<String>, String)>> {
    let rule = rule_text(text, name)?;
    let inner = rule
        .split_once('=')?
        .1
        .trim()
        .strip_prefix('[')?
        .strip_suffix(']')?;

    let mut entries = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth -= 1,
            ',' if depth == 0 => {
                entries.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    entries.push(&inner[start..]);

    Some(
        entries
            .into_iter()
            .map(|entry| match entry.split_once(':') {
                Some((member, ty)) => (Some(member.trim().to_string()), ty.trim().to_string()),
                None => (None, entry.trim().to_string()),
            })
            .collect(),
    )
}

/// The fields of the struct `name` in the Rust source `text`, in order, as each one's CBOR index, name and type.
fn struct_fields(text: &str, name: &str) -> Option<Vec<(usize, String, String)>> {
    let opening = format!("pub struct {name} {{");
    let mut lines = text
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != opening);
    lines.next()?;

    let mut fields = Vec::new();
    let mut index = None;
    for line in lines.take_while(|line| *line != "}") {
        if let Some(rest) = line
            .strip_prefix("#[n(")
            .or_else(|| line.strip_prefix("#[b("))
        {
            index = rest.split(')').next().and_then(|n| n.parse().ok());
        } else if let Some((field, ty)) = line
            .strip_prefix("pub ")
            .and_then(|rest| rest.split_once(':'))
        {
            fields.push((
                index.take()?,
                field.trim().to_string(),
                ty.trim().trim_end_matches(',').to_string(),
            ));
        }
    }

    Some(fields)
}

/// The upper camel case form of a snake case rule name.
fn upper_camel(rule: &str) -> String {
    rule.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

/// Each place where a struct's fields differ by position from a rule's entries, each field named by the prefix and the entry's member name.
fn field_differences(
    fields: &[(usize, String, String)],
    entries: &[(Option<String>, String)],
    prefix: &str,
) -> Vec<String> {
    let mut differences = Vec::new();
    if fields.len() != entries.len() {
        differences.push(format!(
            "{} fields for {} entries",
            fields.len(),
            entries.len()
        ));
    }

    for (position, entry) in entries.iter().enumerate() {
        // A bare entry names both the field and its type.
        let (expected_name, expected_type) = match entry {
            (Some(member), _) => (format!("{prefix}{member}"), None),
            (None, rule) => (format!("{prefix}{rule}"), Some(upper_camel(rule))),
        };
        let expected = match &expected_type {
            Some(ty) => format!("{expected_name}: {ty}"),
            None => expected_name.clone(),
        };
        match fields.iter().find(|(index, _, _)| *index == position) {
            None => differences.push(format!(
                "no field at index {position}, where the rule has {expected}"
            )),
            Some((_, name, ty)) => {
                if *name != expected_name || expected_type.as_ref().is_some_and(|t| t != ty) {
                    differences.push(format!(
                        "index {position} is {name}: {ty}, where the rule has {expected}"
                    ));
                }
            }
        }
    }

    differences
}

#[test]
fn header_types_name_their_fields_as_the_ledger_rules_do() {
    let pairs = [
        ("HeaderBody", MODEL_RS, "header_body", ""),
        ("HeaderVersionInfo", MODEL_RS, "header_version_info", ""),
        (
            "EbReferencesAnnouncement",
            MODEL_RS,
            "eb_references_announcement",
            "",
        ),
        // Every Praos era shares this type, and its field names carry the rule name as a prefix.
        (
            "OperationalCert",
            BABBAGE_MODEL_RS,
            "operational_cert",
            "operational_cert_",
        ),
    ];

    let mut differences = Vec::new();
    for (ty, source, rule, prefix) in pairs {
        let Some(entries) = rule_entries(DEFS_CDDL, rule) else {
            differences.push(format!("defs.cddl defines no array rule {rule}"));
            continue;
        };
        let Some(fields) = struct_fields(source, ty) else {
            differences.push(format!("no struct {ty} with a CBOR index on each field"));
            continue;
        };
        differences.extend(
            field_differences(&fields, &entries, prefix)
                .into_iter()
                .map(|difference| format!("{ty} against {rule}: {difference}")),
        );
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));

    // `OperationalCert` read without its prefix differs from the rule.
    let entries = rule_entries(DEFS_CDDL, "operational_cert").unwrap();
    let fields = struct_fields(BABBAGE_MODEL_RS, "OperationalCert").unwrap();
    assert!(!field_differences(&fields, &entries, "").is_empty());
}

const FIXTURES_MD: &str = include_str!("../../../test_data/dijkstra-fixtures.md");

/// The ledger commit a vendored CDDL file names on its first line.
fn copied_from(text: &str) -> Option<&str> {
    text.lines()
        .next()?
        .strip_prefix("; Copied from cardano-ledger commit ")?
        .strip_suffix(',')
}

/// The ledger commit the fixtures record gives for the Musashi header readings.
fn musashi_readings_commit() -> Option<&'static str> {
    let mut section = FIXTURES_MD
        .lines()
        .skip_while(|line| *line != "## Musashi headers")
        .skip(1)
        .take_while(|line| !line.starts_with("## "));
    section.find(|line| *line == "### Header readings")?;
    let row = section.find(|line| line.starts_with("| ledger commit |"))?;
    row.split('`').nth(1)
}

#[test]
fn the_header_body_rule_is_from_the_ledger_the_musashi_readings_were_taken_at() {
    let readings = musashi_readings_commit()
        .expect("the fixtures record names the ledger commit of the Musashi header readings");

    assert!(defines_rule(DEFS_CDDL, "header_body"));
    assert_eq!(
        copied_from(DEFS_CDDL),
        Some(readings),
        "defs.cddl defines header_body at another ledger commit than the Musashi header readings"
    );
}

/// Byte strings of the one length `defs.cddl` gives a header field.
fn bytes_of(len: usize) -> impl Strategy<Value = Bytes> {
    prop::collection::vec(any::<u8>(), len).prop_map(Bytes::from)
}

/// Values of `hash32` (`defs.cddl`).
fn hashes() -> impl Strategy<Value = Hash<32>> {
    any::<[u8; 32]>().prop_map(Hash::from)
}

/// Values of `uint .size 8`, the CBOR head boundaries and the maximum beside a uniform draw.
fn u64s() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(0),
        Just(1),
        Just(23),
        Just(24),
        Just(u64::from(u32::MAX)),
        Just(1 << 32),
        Just(u64::MAX),
        any::<u64>(),
    ]
}

/// Values of `uint .size 4`, the CBOR head boundaries and the maximum beside a uniform draw.
fn u32s() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(0),
        Just(1),
        Just(23),
        Just(24),
        Just(u32::MAX),
        any::<u32>()
    ]
}

/// Header bodies, each field within the size or range `defs.cddl` gives it.
fn header_bodies() -> impl Strategy<Value = HeaderBody> {
    let vrf_results =
        (bytes_of(64), bytes_of(80)).prop_map(|(output, proof)| VrfCert(output, proof));
    let operational_certs = (bytes_of(32), u64s(), u64s(), bytes_of(64)).prop_map(
        |(hot_vkey, sequence_number, kes_period, sigma)| OperationalCert {
            operational_cert_hot_vkey: hot_vkey,
            operational_cert_sequence_number: sequence_number,
            operational_cert_kes_period: kes_period,
            operational_cert_sigma: sigma,
        },
    );
    let versions = (u32s(), u32s()).prop_map(
        |(highest_supported_major_version, self_reported_software_tag)| HeaderVersionInfo {
            highest_supported_major_version,
            self_reported_software_tag,
        },
    );
    let eb_references_announcements = prop_oneof![
        (hashes(), u32s()).prop_map(|(eb_hash, eb_size)| Nullable::Some(
            EbReferencesAnnouncement { eb_hash, eb_size }
        )),
        Just(Nullable::Null),
    ];
    (
        (u64s(), u64s(), prop::option::of(hashes())),
        (bytes_of(32), bytes_of(32), vrf_results),
        (u32s().prop_map(u64::from), hashes()),
        (operational_certs, versions),
        (any::<bool>(), eb_references_announcements),
    )
        .prop_map(
            |(
                (block_number, slot, prev_hash),
                (issuer_vkey, vrf_vkey, vrf_result),
                (block_body_size, block_body_hash),
                (operational_cert, header_version_info),
                (block_body_contains_leios_cert, eb_references_announcement),
            )| HeaderBody {
                block_number,
                slot,
                prev_hash,
                issuer_vkey,
                vrf_vkey,
                vrf_result,
                block_body_size,
                block_body_hash,
                operational_cert,
                header_version_info,
                block_body_contains_leios_cert,
                eb_references_announcement,
            },
        )
}

/// Headers whose body signature is the `kes_signature` length `defs.cddl` gives.
fn headers() -> impl Strategy<Value = Header<'static>> {
    (header_bodies(), bytes_of(448)).prop_map(|(header_body, body_signature)| Header {
        header_body: header_body.into(),
        body_signature,
    })
}

proptest! {
    #[test]
    fn header_round_trips_through_cbor(header in headers()) {
        let bytes = minicbor::to_vec(&header).unwrap();
        let decoded: Header = minicbor::decode(&bytes).unwrap();
        prop_assert_eq!(&*decoded.header_body, &*header.header_body);
        prop_assert_eq!(&decoded.body_signature, &header.body_signature);
        prop_assert_eq!(minicbor::to_vec(&decoded).unwrap(), bytes);
    }
}

#[test]
fn conway_header_is_refused_as_dijkstra() {
    let conway = hex::decode(include_str!("../../../test_data/conway1.block")).unwrap();
    let (_, block): (u16, crate::conway::Block) = minicbor::decode(&conway).unwrap();
    let raw = block.header.raw_cbor();

    let decoded: Result<KeepRaw<'_, Header>, _> = minicbor::decode(raw);
    assert!(
        decoded.is_err(),
        "a ten field Conway header must not decode as a Dijkstra header"
    );
}

/// A `proposal_procedure` whose `gov_action` is a `parameter_change_action`
/// setting one key. Hand built, because no fixture carries a proposal.
fn proposal_setting(key: u64) -> Vec<u8> {
    let hex_str = match key {
        0 => include_str!("../../../test_data/proposal-param-change-key0.hex"),
        48 => include_str!("../../../test_data/proposal-param-change-key48.hex"),
        other => panic!("no proposal fixture sets key {other}"),
    };

    hex::decode(hex_str).expect("invalid hex")
}

/// A short type would turn a key 48 change into an update that changes nothing.
#[test]
fn a_proposal_keeps_the_dijkstra_parameter_keys() {
    // Key 0 exists in every era, so a failure here is about the proposal shape.
    let shared_key = proposal_setting(0);
    let decoded: ProposalProcedure =
        minicbor::decode(&shared_key).expect("a proposal setting key 0 must decode");
    assert_eq!(
        hex::encode(minicbor::to_vec(&decoded).unwrap()),
        hex::encode(&shared_key),
        "a proposal setting key 0 lost bytes on re-encode"
    );

    let dijkstra_key = proposal_setting(48);
    let decoded: ProposalProcedure =
        minicbor::decode(&dijkstra_key).expect("a proposal setting key 48 must decode");
    assert_eq!(
        hex::encode(minicbor::to_vec(&decoded).unwrap()),
        hex::encode(&dijkstra_key),
        "a proposal setting key 48 lost it on re-encode, so the update type this era's gov_action carries stops short of 48"
    );

    match decoded.gov_action {
        GovAction::ParameterChange(_, update, _) => assert_eq!(
            update.max_ref_script_size_per_endorser_block,
            Some(20_000),
            "key 48 decoded into no field"
        ),
        other => panic!("expected a parameter change action, found {other:?}"),
    }
}

#[test]
fn a_parameter_update_re_encodes_every_key_and_each_nil() {
    let cases = [
        // Key 38 set to a value, the shape every earlier key has.
        ("38 set", "a11826d81e820301"),
        // Keys 49 to 56, with 50 and 54 as tag 30 rationals.
        (
            "49 to 56",
            "a8183118711832d81e8207031833187218341873183518741836d81e8201091837187518381876",
        ),
        // Keys 38 and 53 set to nil, which the CDDL admits for those two keys alone.
        ("38 and 53 nil", "a21826f61835f6"),
    ];

    let mut lost = Vec::new();
    for (label, hex_str) in cases {
        let bytes = hex::decode(hex_str).unwrap();
        let update: ProtocolParamUpdate = minicbor::decode(&bytes)
            .unwrap_or_else(|e| panic!("{label}: the update did not decode: {e:?}"));
        let encoded = hex::encode(minicbor::to_vec(&update).unwrap());
        if encoded != hex_str {
            lost.push((label, encoded));
        }
    }

    assert_eq!(lost, vec![], "these updates lost a key on re-encode");
}

/// `pool_params` carries `? bls_key : bls_key/ nil` (`defs.cddl`) between
/// `vrf_keyhash` and `pledge`. Every fixture certificate reaches the wire
/// inside a `KeepRaw` body, so without this the length choice runs nowhere.
#[test]
fn a_pool_registration_re_encodes_each_bls_key_state() {
    // A real registration off the chain, so the fields around the slot are the node's.
    let mut populated = None;
    for (_, block_str) in TEST_BLOCKS.iter() {
        let bytes = hex::decode(block_str).unwrap();
        let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();
        for tx in block.block_body.transactions.iter() {
            let body = tx.transaction_body.clone().unwrap();
            let Some(certificates) = body.certificates else {
                continue;
            };
            for certificate in certificates.iter() {
                if matches!(certificate, Certificate::PoolRegistration { .. }) {
                    populated = Some(certificate.clone());
                }
            }
        }
    }
    let populated = populated.expect("the fixtures must carry a pool registration");

    let Certificate::PoolRegistration { ref bls_key, .. } = populated else {
        unreachable!()
    };
    assert!(
        matches!(bls_key, Some(crate::Nullable::Some(_))),
        "the chain carries this slot populated, which is the state the other two are built from"
    );

    let in_state = |slot| {
        let mut certificate = populated.clone();
        if let Certificate::PoolRegistration { bls_key, .. } = &mut certificate {
            *bls_key = slot;
        }
        certificate
    };

    let states = [
        ("populated", populated.clone(), 0x8b),
        ("nil", in_state(Some(crate::Nullable::Null)), 0x8b),
        ("absent", in_state(None), 0x8a),
    ];

    let mut encodings = Vec::new();
    for (label, certificate, array_header) in states.iter() {
        let bytes = minicbor::to_vec(certificate).unwrap();
        assert_eq!(
            bytes[0], *array_header,
            "{label}: the slot decides the array length"
        );

        let back: Certificate = minicbor::decode(&bytes)
            .unwrap_or_else(|e| panic!("{label}: a pool registration did not decode: {e:?}"));
        assert_eq!(&back, certificate, "{label}");

        encodings.push((label, bytes));
    }

    assert_ne!(
        encodings[0].1, encodings[1].1,
        "a populated slot and a nil slot must not encode alike"
    );
    assert_ne!(
        encodings[1].1, encodings[2].1,
        "a nil slot and an absent slot must not encode alike"
    );
}

/// No fixture carries either shape, so without this the encoder's four
/// element branch and the decoder's refusal of `false` run nowhere.
#[test]
fn a_mempool_transaction_re_encodes_both_accepted_shapes() {
    let bytes = hex::decode(TEST_BLOCKS[WITH_TRANSACTIONS].1).unwrap();
    let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();
    let tx = block
        .block_body
        .transactions
        .first()
        .expect("this fixture must carry at least one transaction");

    let three = tx.to_mempool_transaction();
    let three_bytes = minicbor::to_vec(&three).unwrap();
    assert_eq!(
        three_bytes[0], 0x83,
        "a mempool transaction is three elements"
    );
    let back: MempoolTransaction = minicbor::decode(&three_bytes).unwrap();
    assert_eq!(back, three);

    let mut four = three.clone();
    four.is_valid_supplied = true;
    let four_bytes = minicbor::to_vec(&four).unwrap();
    assert_eq!(four_bytes[0], 0x84, "the tolerated form is four elements");
    let back: MempoolTransaction = minicbor::decode(&four_bytes).unwrap();
    assert_eq!(back, four);
    assert!(back.is_valid_supplied);

    // The body and the witness set replay their own bytes, so the flag's position
    // is computable. Checking the byte stops the refusal below firing elsewhere.
    let flag_at =
        1 + tx.transaction_body.raw_cbor().len() + tx.transaction_witness_set.raw_cbor().len();
    assert_eq!(four_bytes[flag_at], 0xf5, "the flag should be `true` here");

    let mut with_false = four_bytes.clone();
    with_false[flag_at] = 0xf4;
    let refused: Result<MempoolTransaction, _> = minicbor::decode(&with_false);
    assert!(
        refused.is_err(),
        "`false` is not an allowed value for the flag"
    );
}

/// An empty array has no first element to decide the arm on, so it is refused.
#[test]
fn an_empty_guards_array_is_refused() {
    let keyhash = [0x11u8; 28];

    let mut empty = vec![0x80];
    empty.push(0x58);
    empty.push(0x1c);
    empty.extend_from_slice(&keyhash);

    // The byte string after the empty array is not part of it.
    let decoded: Result<Guards, _> = minicbor::decode(&empty);
    assert!(
        decoded.is_err(),
        "an empty guards array must be refused, decoded as {:?}",
        decoded.ok()
    );

    // The same shape with one element decodes, so the refusal is about emptiness.
    let mut one_keyhash = vec![0x81, 0x58, 0x1c];
    one_keyhash.extend_from_slice(&keyhash);
    let decoded: Guards =
        minicbor::decode(&one_keyhash).expect("a one element addr_keyhash guards must decode");
    assert!(matches!(decoded, Guards::AddrKeyhashes(_)));

    let mut one_credential = vec![0x81, 0x82, 0x00, 0x58, 0x1c];
    one_credential.extend_from_slice(&keyhash);
    let decoded: Guards =
        minicbor::decode(&one_credential).expect("a one element credential guards must decode");
    assert!(matches!(decoded, Guards::Credentials(_)));
}

/// The bytes of a body with one input and no outputs, ending with the given hex keys.
fn body_ending(top: bool, rest: &str) -> &'static [u8] {
    let (header, fee) = if top { ("a4", "0200") } else { ("a3", "") };
    let input = format!("d9010281825820{}00", "03".repeat(32));
    generated(&format!("{header}00{input}0180{fee}{rest}"))
}

#[test]
fn a_guards_set_with_a_key_in_either_body_reads_as_that_key() {
    let one = format!("0ed9010281581c{}", "06".repeat(28));
    let top: TransactionBody = decode_all(body_ending(true, &one));
    assert!(matches!(top.guards, Some(Guards::AddrKeyhashes(_))));
    let sub: SubTransactionBody = decode_all(body_ending(false, &one));
    assert!(matches!(sub.guards, Some(Guards::AddrKeyhashes(_))));
}

#[test]
fn an_empty_guards_set_in_either_body_is_refused() {
    for empty in ["d9010280", "80", "9fff"] {
        let rest = format!("0e{empty}");
        let top: Result<TransactionBody, _> = minicbor::decode(body_ending(true, &rest));
        assert!(top.is_err(), "{empty} read as {:?}", top.ok());
        let sub: Result<SubTransactionBody, _> = minicbor::decode(body_ending(false, &rest));
        assert!(sub.is_err(), "{empty} read as {:?}", sub.ok());
    }
}

/// A type reaching Alonzo's native script from here would refuse a whole
/// block over a guard clause in a transaction that used the array form.
#[test]
fn the_array_form_of_auxiliary_data_carries_this_eras_native_scripts() {
    let keyhash = [0x7a; 28];

    // `[{}, [[6, [0, h'..']]]]`, one guard clause in the array form.
    let mut aux = vec![0x82, 0xa0, 0x81, 0x82, 0x06, 0x82, 0x00, 0x58, 0x1c];
    aux.extend_from_slice(&keyhash);

    let decoded: AuxiliaryData =
        minicbor::decode(&aux).expect("the array form carrying a guard clause must decode");

    let AuxiliaryData::ShelleyMa(inner) = &decoded else {
        panic!("an array must decode as the ShelleyMa arm, found {decoded:?}");
    };
    let scripts = inner
        .auxiliary_scripts
        .as_ref()
        .expect("a guard clause must not make the whole auxiliary scripts field read as absent");
    assert_eq!(scripts.len(), 1);
    assert!(
        matches!(scripts[0], NativeScript::ScriptRequireGuard(_)),
        "the guard clause must survive, found {:?}",
        scripts[0]
    );

    assert_eq!(
        hex::encode(minicbor::to_vec(&decoded).unwrap()),
        hex::encode(&aux),
        "the array form must re-encode to the bytes it was read from"
    );
}

/// `script_n_of_k`'s threshold is `int64` here just as in alonzo (`defs.cddl`
/// carries the note in both); the extremes are where an unsigned regression
/// would fail first.
#[test]
fn n_of_k_threshold_is_signed_at_the_extremes() {
    for n in [i64::MIN, -1, 0, i64::MAX] {
        let script = NativeScript::ScriptNOfK(n, vec![]);
        let bytes = minicbor::to_vec(&script).unwrap();
        let decoded: NativeScript = minicbor::decode(&bytes).unwrap();
        assert_eq!(decoded, script, "round trip for n={n}");

        let alonzo_bytes =
            minicbor::to_vec(crate::alonzo::NativeScript::ScriptNOfK(n, vec![])).unwrap();
        assert_eq!(
            bytes, alonzo_bytes,
            "wire bytes must match alonzo's for n={n}"
        );
    }
}

/// The header hash each fixture was cut against, from `test_data/dijkstra-fixtures.md`.
const HEADER_HASHES: &[(&str, &str)] = &[
    (
        "dijkstra1",
        "d0c2a26a0192baf397b75cd38137987d82036c269089362842888279f3e19daf",
    ),
    (
        "dijkstra2",
        "adb23531ebb61891912e6a4bdabcbaaa053223d2de342eedbaa9b6af4fb526f3",
    ),
    (
        "dijkstra3",
        "294b3df1e6758e6f17f2b5a09ed469c6ec37c2db4d274264c8ee5edabe31229a",
    ),
    (
        "dijkstra4",
        "f8926da4333a3ce5fdb7b60a00d80eb23da0823c6962f06abfdee149b59dae41",
    ),
    (
        "dijkstra5",
        "7b7c9f48ac331106e9f9ef03856090bc6275f09fca5bb4c789068d04c54b079a",
    ),
    (
        "dijkstra6",
        "dec1d7087ff0191191fd3bac1559ae1b9c40b93ad33ec9cfba1f2e4722019a23",
    ),
    (
        "dijkstra7",
        "920a4883bf663cd3640af8ee87292edd391ff9b99debef2ba556f2f8e9d5761d",
    ),
    (
        "dijkstra8",
        "33a48eee693522320891dd4d1da8ee33c288c854eb25337802dbc4c912571d07",
    ),
    (
        "dijkstra9",
        "112495349409ccaa7a57e810aa59b014337612438a3e07cd5ce1bb3126dfbbea",
    ),
    (
        "dijkstra10",
        "917c72dcd2d2222df5cc82fcebea55c4f9135e5f1491afd66d79d48d52e42f60",
    ),
    (
        "dijkstra11",
        "e45c1dc810ddfb36ffb9647eaf08861b4611fb4e872a227c00337dddf2680b8c",
    ),
    (
        "dijkstra12",
        "3e0e56a9af0cb26e0641747ca835874135d02d35a29820a5e4de6beb37c17914",
    ),
    (
        "dijkstra13",
        "cf522686b27e452b3e261904058c7e323f3723e2f5c629e5a7542579b59474b4",
    ),
    (
        "dijkstra14",
        "9b481f4b4fa46de9a1bde085570b5fc9d90f161f99bde7f63bfe4ed20dbc37bf",
    ),
    (
        "dijkstra15",
        "0db84efa0259153a240cecacd0f9e52f942d40f96b132ebd0d5b3526e19b3a7b",
    ),
    (
        "dijkstra-rc-2026w42-7",
        "0d88c2182f7b6f1c2796677109d918c430538bf6b4df11c1ebf29a94243a3cd6",
    ),
    (
        "dijkstra-rc-2026w42-11",
        "f2fccd6e970425d1403101bc6553a4fb6a548a27d465fd29ae4c2ab11992b204",
    ),
];

/// The hash is over the header CBOR span, so it also pins where the body begins.
#[test]
fn every_fixture_hashes_to_its_recorded_header_hash() {
    assert_eq!(
        HEADER_HASHES.len(),
        TEST_BLOCKS.len(),
        "every fixture needs a recorded hash, and no row may name a fixture that is gone"
    );

    for (name, expected) in HEADER_HASHES.iter() {
        let block = block_of(name);
        let hashed = pallas_crypto::hash::Hasher::<256>::hash(block.header.raw_cbor());
        assert_eq!(
            hex::encode(hashed),
            *expected,
            "{name}: the header does not hash to the value it was cut against"
        );
    }

    let first = block_of("dijkstra1");
    let mut damaged = first.header.raw_cbor().to_vec();
    let last = damaged.len() - 1;
    damaged[last] ^= 0x01;
    assert_ne!(
        hex::encode(pallas_crypto::hash::Hasher::<256>::hash(&damaged)),
        HEADER_HASHES[0].1,
        "one flipped bit must change the header hash"
    );
}

/// Every value is read out of the block, because asking only whether the slot
/// is non nil would pass on a certificate decoded into the wrong two fields.
#[test]
fn a_block_carrying_both_leios_fields_reads_both() {
    let block = block_of("dijkstra8");
    let header = header_of("dijkstra8");

    // The header's flag and the body's slot are independent, and they agree.
    assert!(
        header.header_body.block_body_contains_leios_cert,
        "dijkstra8 is a block whose header says it carries a certificate"
    );

    let crate::Nullable::Some(certificate) = &block.block_body.leios_certificate else {
        panic!("dijkstra8 must carry a leios certificate in its block body");
    };

    assert_eq!(
        hex::encode(certificate.signers.as_slice()),
        "f218a17300000e08200200"
    );
    assert_eq!(certificate.signers.len(), 11);
    assert_eq!(
        hex::encode(certificate.signature.as_slice()),
        "b033236ab20c0f6aeec3a32c78500aa532c23c442f914e4688e831a7972524955e2ceaa29a898ec813f7993d08bd6d18"
    );
    assert_eq!(
        certificate.signature.len(),
        48,
        "a BLS12-381 signature is 48 bytes"
    );

    let crate::Nullable::Some(announcement) = &header.header_body.eb_references_announcement else {
        panic!("dijkstra8 must carry an endorser block announcement");
    };
    assert_eq!(
        hex::encode(announcement.eb_hash),
        "de5f4b812d0e6dc3129510c6663de4ea99bbd6bf019ec2d541853242926fd446"
    );
    assert_eq!(announcement.eb_hash.as_ref().len(), 32);
    assert_eq!(announcement.eb_size, 39495);

    // Peras is reserved and unused, so this slot is the empty answer.
    assert!(matches!(
        block.block_body.peras_certificate,
        crate::Nullable::Null
    ));
}

/// A model that read the certificate out of the announcement, or set the flag
/// from either, would pass on every other block in the set.
#[test]
fn a_certificate_travels_without_an_announcement() {
    let block = block_of("dijkstra9");
    let header = header_of("dijkstra9");

    assert!(header.header_body.block_body_contains_leios_cert);
    assert!(
        matches!(
            header.header_body.eb_references_announcement,
            crate::Nullable::Null
        ),
        "dijkstra9 is the block that certifies without announcing"
    );

    let crate::Nullable::Some(certificate) = &block.block_body.leios_certificate else {
        panic!("dijkstra9 must carry a leios certificate");
    };
    assert_eq!(
        hex::encode(certificate.signers.as_slice()),
        "fb38a17604001208208000"
    );
    assert_eq!(
        hex::encode(certificate.signature.as_slice()),
        "aaffc43163076f2f58434d4b4d68c34afe09b45bc6da439cdef3d09ecba6b395a55335ba4a2f1feb6eba3096b0abe250"
    );
    assert_eq!(certificate.signature.len(), 48);

    // The two certificates differ, so neither test reads a decoder constant.
    let other = block_of("dijkstra8");
    let crate::Nullable::Some(first) = &other.block_body.leios_certificate else {
        unreachable!()
    };
    assert_ne!(first.signers, certificate.signers);
    assert_ne!(first.signature, certificate.signature);

    // And the other direction of the pair: a block with neither field.
    let plain = block_of("dijkstra11");
    assert!(matches!(
        plain.block_body.leios_certificate,
        crate::Nullable::Null
    ));
    assert!(matches!(
        header_of("dijkstra11")
            .header_body
            .eb_references_announcement,
        crate::Nullable::Null
    ));
    assert!(
        !header_of("dijkstra11")
            .header_body
            .block_body_contains_leios_cert
    );
}

/// `eb_references_announcement = [eb_hash : hash32, eb_size : uint .size 4]` (`defs.cddl`).
/// dijkstra15 announces 71103 bytes, past what two bytes hold, so the size is
/// written as a five byte uint where dijkstra8's 39495 is a three byte one.
#[test]
fn an_announced_size_reaches_the_five_byte_uint() {
    assert!(
        71103 > u32::from(u16::MAX),
        "the wide case has to be past what a two byte uint holds"
    );

    for (name, size, head, payload) in [
        ("dijkstra8", 39495u32, 0x19u8, 2usize),
        ("dijkstra15", 71103, 0x1a, 4),
    ] {
        let block = block_of(name);
        let header = header_of(name);

        let crate::Nullable::Some(announcement) = &header.header_body.eb_references_announcement
        else {
            panic!("{name} must carry an endorser block announcement");
        };
        assert_eq!(announcement.eb_size, size, "{name}: the announced size");
        assert_eq!(
            announcement.eb_hash.as_ref().len(),
            32,
            "{name}: the announced hash"
        );

        let encoded = minicbor::to_vec(announcement).unwrap();
        assert_eq!(
            encoded[35], head,
            "{name}: the CBOR head byte the size re-encodes to"
        );
        assert_eq!(
            encoded.len(),
            36 + payload,
            "{name}: the size head byte is followed by {payload} payload bytes"
        );

        let raw = block.header.raw_cbor();
        assert!(
            raw.windows(encoded.len()).any(|w| w == encoded),
            "{name}: the announcement did not re-encode to a span of the header it was read from"
        );
    }
}

/// Transaction body key 3 is `ttl`, and dijkstra10 carries both output forms
/// at once, so one block reads the map form and the legacy array form.
#[test]
fn a_ttl_and_both_output_forms_are_read_from_one_block() {
    let block = block_of("dijkstra10");

    let mut ttls = Vec::new();
    let mut map_outputs = 0usize;
    let mut array_outputs = 0usize;

    for tx in block.block_body.transactions.iter() {
        let body = tx.transaction_body.clone().unwrap();
        if let Some(ttl) = body.ttl {
            ttls.push(ttl);
        }
        for output in body.outputs.iter() {
            match output {
                TransactionOutput::PostAlonzo(_) => map_outputs += 1,
                TransactionOutput::Legacy(_) => array_outputs += 1,
            }
        }
    }

    // A model with no field for key 3 would skip it in and replay it out, so
    // the round trip cannot see it and this is what does.
    assert_eq!(
        ttls,
        vec![468_996],
        "dijkstra10 sets ttl on exactly one of its seven transactions"
    );

    assert_eq!(
        (map_outputs, array_outputs),
        (5, 2),
        "dijkstra10 carries five map form outputs and two legacy array ones"
    );

    let first = block.block_body.transactions.first().unwrap();
    let body = first.transaction_body.clone().unwrap();
    let TransactionOutput::PostAlonzo(output) = body.outputs.first().unwrap() else {
        panic!("dijkstra10's first transaction pays to a map form output");
    };
    assert!(
        !output.address.is_empty(),
        "a map form output carries an address at key 0"
    );
    assert!(
        matches!(output.value, Value::Coin(_)),
        "this output pays plain ada"
    );
    assert!(
        output.datum_option.is_none(),
        "no datum option exists anywhere on this chain"
    );
    assert!(
        output.script_ref.is_none(),
        "no script reference exists anywhere on this chain"
    );
}

/// `delegation_to_drep_cert = (9, stake_credential, drep)` (`defs.cddl`).
/// dijkstra13 is the only fixture that reaches the tag 9 arm.
#[test]
fn a_vote_delegation_certificate_is_read_from_the_chain() {
    let block = block_of("dijkstra13");

    let mut certificates = Vec::new();
    for tx in block.block_body.transactions.iter() {
        let body = tx.transaction_body.clone().unwrap();
        if let Some(found) = body.certificates {
            certificates.extend(found.iter().cloned());
        }
    }

    assert_eq!(
        certificates.len(),
        2,
        "dijkstra13 carries a registration and a vote delegation"
    );

    let delegation = certificates
        .iter()
        .find(|c| matches!(c, Certificate::VoteDeleg(..)))
        .expect("dijkstra13 must carry a vote delegation certificate");
    let Certificate::VoteDeleg(credential, drep) = delegation else {
        unreachable!()
    };
    assert!(
        matches!(credential, StakeCredential::AddrKeyhash(_)),
        "this delegation is by key hash, found {credential:?}"
    );
    assert!(
        matches!(drep, DRep::Abstain),
        "this delegation is to the predefined abstain drep, found {drep:?}"
    );

    // A different arm, so the find above chose rather than took the only one.
    assert!(
        certificates
            .iter()
            .any(|c| matches!(c, Certificate::Reg(..))),
        "the block's other certificate is a registration"
    );

    let round: Certificate = minicbor::decode(&minicbor::to_vec(delegation).unwrap()).unwrap();
    assert_eq!(&round, delegation);
}

/// The fixture set holds both arms. If the bare arm ever left it, the round
/// trip would go on passing with the arm exercised by nothing.
#[test]
fn a_set_re_encodes_the_arm_it_was_read_from() {
    let mut tagged = 0usize;
    let mut bare = 0usize;

    for (name, block_str) in TEST_BLOCKS.iter() {
        let bytes = hex::decode(block_str).unwrap();
        let (_, block): BlockWrapper = minicbor::decode(&bytes).unwrap();

        for (i, tx) in block.block_body.transactions.iter().enumerate() {
            let body = tx.transaction_body.clone().unwrap();
            match body.inputs.arm() {
                SetArm::Tagged => tagged += 1,
                SetArm::Bare => bare += 1,
            }

            // Key 0 is the body map's first key, so the inputs span starts two
            // bytes in. Both of those bytes are checked rather than assumed.
            let raw = tx.transaction_body.raw_cbor();
            assert!(
                (0xa0..=0xb7).contains(&raw[0]),
                "{name} transaction {i}: a body is a map of at most 23 keys"
            );
            assert_eq!(
                raw[1], 0x00,
                "{name} transaction {i}: inputs are the body's first key"
            );
            assert!(
                raw[2..].starts_with(&minicbor::to_vec(&body.inputs).unwrap()),
                "{name} transaction {i}: the inputs did not re-encode to the span they were read from"
            );
        }
    }

    assert_eq!(
        (tagged, bare),
        (39, 7),
        "the fixtures carry thirty nine tagged input sets and seven bare ones"
    );

    // A type that normalised the arms would satisfy everything above and fail here.
    let built: Set<u8> = vec![1u8, 2].into();
    assert_eq!(
        built.arm(),
        SetArm::Tagged,
        "a set that was built rather than decoded writes the tagged arm"
    );
    assert_ne!(
        hex::encode(minicbor::to_vec(&built).unwrap()),
        hex::encode(minicbor::to_vec(built.clone().with_arm(SetArm::Bare)).unwrap()),
        "the two arms must not encode alike"
    );
}

/// `certificates : nonempty_set<certificate>` (`defs.cddl`). Every other
/// fixture writes that set under tag 258, and dijkstra14 writes it bare, so
/// both arms of the body's key 4 are read from real bytes rather than one.
#[test]
fn a_certificate_set_is_read_on_both_arms_from_the_chain() {
    let mut tagged = Vec::new();
    let mut bare = Vec::new();

    for (name, _) in TEST_BLOCKS.iter() {
        let block = block_of(name);

        for tx in block.block_body.transactions.iter() {
            let body = tx.transaction_body.clone().unwrap();
            let Some(certificates) = body.certificates else {
                continue;
            };

            let encoded = minicbor::to_vec(&certificates).unwrap();
            match certificates.arm() {
                SetArm::Tagged => {
                    assert_eq!(
                        encoded[0], 0xd9,
                        "{name}: a tagged certificate set re-encodes under a two byte tag"
                    );
                    tagged.push(*name);
                }
                SetArm::Bare => {
                    assert_eq!(
                        encoded[0] >> 5,
                        4,
                        "{name}: a bare certificate set re-encodes as a plain array"
                    );
                    bare.push(*name);
                }
            }
        }
    }

    assert_eq!(
        bare,
        vec!["dijkstra14"],
        "dijkstra14 is the fixture whose transaction body writes its certificates bare"
    );
    assert_eq!(
        tagged.len(),
        10,
        "every other certificate set in the fixtures is tagged, and found {tagged:?}"
    );

    let block = block_of("dijkstra14");
    let tx = block
        .block_body
        .transactions
        .iter()
        .next()
        .expect("dijkstra14 carries a transaction");
    let body = tx.transaction_body.clone().unwrap();
    let certificates = body
        .certificates
        .expect("dijkstra14 carries the certificates key");

    assert_eq!(certificates.len(), 1);
    assert!(
        matches!(certificates[0], Certificate::PoolRegistration { .. }),
        "dijkstra14 registers a pool, found {:?}",
        certificates[0]
    );
    assert_eq!(
        body.inputs.arm(),
        SetArm::Bare,
        "dijkstra14 writes its input set bare as well"
    );
}

/// So the test above is about the guard clause and not about the array form.
#[test]
fn the_array_form_still_carries_a_clause_every_era_has() {
    let keyhash = [0x5c; 28];

    let mut aux = vec![0x82, 0xa0, 0x81, 0x82, 0x00, 0x58, 0x1c];
    aux.extend_from_slice(&keyhash);

    let decoded: AuxiliaryData = minicbor::decode(&aux).expect("must decode");

    let AuxiliaryData::ShelleyMa(inner) = &decoded else {
        panic!("an array must decode as the ShelleyMa arm")
    };
    let scripts = inner.auxiliary_scripts.as_ref().expect("readable");
    assert_eq!(scripts.len(), 1);
    assert!(matches!(scripts[0], NativeScript::ScriptPubkey(_)));

    assert_eq!(
        hex::encode(minicbor::to_vec(&decoded).unwrap()),
        hex::encode(&aux)
    );
}

#[test]
fn a_set_of_one_element_reads_on_both_arms() {
    let tagged = [0xd9, 0x01, 0x02, 0x81, 0x01];
    let bare = [0x81, 0x01];

    let decoded: NonEmptySet<u64> =
        minicbor::decode(&tagged).expect("a tagged one element nonempty set must decode");
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded.arm(), SetArm::Tagged);

    let decoded: NonEmptySet<u64> =
        minicbor::decode(&bare).expect("a bare one element nonempty set must decode");
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded.arm(), SetArm::Bare);

    let empty: Set<u64> = minicbor::decode(&[0x80]).expect("an empty set must decode");
    assert!(empty.is_empty());
    let empty: Set<u64> =
        minicbor::decode(&[0xd9, 0x01, 0x02, 0x80]).expect("an empty tagged set must decode");
    assert!(empty.is_empty());
}

#[test]
fn an_empty_array_is_not_a_nonempty_set() {
    let cases: &[(&str, &[u8])] = &[
        ("tagged", &[0xd9, 0x01, 0x02, 0x80]),
        ("bare", &[0x80]),
        ("tagged indefinite", &[0xd9, 0x01, 0x02, 0x9f, 0xff]),
        ("bare indefinite", &[0x9f, 0xff]),
    ];

    for (arm, bytes) in cases {
        let err = minicbor::decode::<NonEmptySet<u64>>(bytes)
            .expect_err("an empty nonempty_set must not decode");
        assert!(
            err.to_string().contains("a nonempty set"),
            "the {arm} empty array was refused for some other reason: {err}"
        );
    }
}

#[test]
fn a_body_field_typed_nonempty_refuses_an_empty_array() {
    let top: &[u8] = &[0xa3, 0x00, 0x80, 0x01, 0x80, 0x02, 0x00];
    let sub: &[u8] = &[0xa2, 0x00, 0x80, 0x01, 0x80];
    minicbor::decode::<TransactionBody>(top).expect("a body without the field must decode");
    minicbor::decode::<SubTransactionBody>(sub).expect("a sub body without the field must decode");

    let with_empty = |body: &[u8], key: u8| {
        let mut bytes = vec![body[0] + 1];
        bytes.extend_from_slice(&body[1..]);
        bytes.extend_from_slice(&[key, 0x80]);
        bytes
    };
    for key in [4, 13, 18, 20, 23] {
        let err = minicbor::decode::<TransactionBody>(&with_empty(top, key))
            .expect_err("an empty nonempty field must not decode");
        assert!(
            err.to_string().contains("a nonempty set"),
            "body key {key} was refused for some other reason: {err}"
        );
    }
    for key in [4, 18, 20] {
        let err = minicbor::decode::<SubTransactionBody>(&with_empty(sub, key))
            .expect_err("an empty nonempty field must not decode");
        assert!(
            err.to_string().contains("a nonempty set"),
            "sub body key {key} was refused for some other reason: {err}"
        );
    }
}

#[test]
fn an_empty_script_set_in_a_witness_set_is_refused() {
    let err = minicbor::decode::<WitnessSet>(&[0xa1, 0x06, 0xd9, 0x01, 0x02, 0x80])
        .expect_err("an empty plutus_v2_script set must not decode");
    assert!(
        err.to_string().contains("a nonempty set"),
        "the empty script set was refused for some other reason: {err}"
    );
}

#[test]
fn an_empty_bootstrap_witness_set_is_refused() {
    let one = hex::decode(format!(
        "a102d9010281845820{}5840{}5820{}41a0",
        "11".repeat(32),
        "22".repeat(64),
        "33".repeat(32)
    ))
    .unwrap();
    let witnesses: WitnessSet = decode_all(&one);
    assert_eq!(witnesses.bootstrap_witness.map(|set| set.len()), Some(1));

    let err = minicbor::decode::<WitnessSet>(&[0xa1, 0x02, 0xd9, 0x01, 0x02, 0x80])
        .expect_err("an empty bootstrap witness set must not decode");
    assert!(
        err.to_string().contains("a nonempty set"),
        "the empty bootstrap witness set was refused for some other reason: {err}"
    );
}

#[test]
fn cost_models_keeps_a_key_the_named_fields_do_not_cover() {
    // a2                      map of two keys
    //   00  82 01 02          key 0, the PlutusV1 model [1, 2]
    //   04  81 03             key 4, inside the CDDL's 4 .. 255 wildcard
    let with_wildcard_key = [0xa2, 0x00, 0x82, 0x01, 0x02, 0x04, 0x81, 0x03];

    let decoded: CostModels =
        minicbor::decode(&with_wildcard_key).expect("a cost models map with key 4 must decode");
    assert_eq!(decoded.plutus_v1, Some(vec![1, 2]));
    assert_eq!(decoded.unknown.get(&4), Some(&vec![3]));
    assert_eq!(
        hex::encode(minicbor::to_vec(&decoded).unwrap()),
        hex::encode(with_wildcard_key),
        "the cost model under key 4 was dropped on re-encode"
    );

    let named_only = [0xa1, 0x00, 0x82, 0x01, 0x02];
    let decoded: CostModels = minicbor::decode(&named_only).expect("a named key must decode");
    assert!(decoded.unknown.is_empty());
    assert_eq!(
        hex::encode(minicbor::to_vec(&decoded).unwrap()),
        hex::encode(named_only)
    );
}

#[test]
fn the_legal_account_balance_interval_forms_still_read() {
    let cases: &[(&str, &[u8], AccountBalanceInterval)] = &[
        (
            "bounded",
            &[0x82, 0x01, 0x02],
            AccountBalanceInterval::Bounded(1, 2),
        ),
        (
            "lower",
            &[0x82, 0x01, 0xf6],
            AccountBalanceInterval::LowerBound(1),
        ),
        (
            "upper",
            &[0x82, 0xf6, 0x02],
            AccountBalanceInterval::UpperBound(2),
        ),
        ("bare coin", &[0x0a], AccountBalanceInterval::Exact(10)),
        (
            "indefinite",
            &[0x9f, 0x01, 0x02, 0xff],
            AccountBalanceInterval::Bounded(1, 2),
        ),
    ];

    for (name, bytes, want) in cases {
        let decoded: AccountBalanceInterval =
            minicbor::decode(bytes).unwrap_or_else(|e| panic!("the {name} form must decode: {e}"));
        assert_eq!(&decoded, want, "the {name} form read as something else");
    }

    let definite_in_a_map = [
        0xa2, // map of two reward accounts
        0x41, 0x01, 0x82, 0x01, 0x02, // the first carries a bounded interval
        0x41, 0x02, 0x0a, // the second carries a bare coin
    ];
    let decoded: AccountBalanceIntervals =
        minicbor::decode(&definite_in_a_map).expect("a map of definite intervals must decode");
    assert_eq!(decoded.len(), 2);

    let indefinite_in_a_map = [
        0xa2, 0x41, 0x01, 0x9f, 0x01, 0x02, 0xff, // an indefinite interval
        0x41, 0x02, 0x0a,
    ];
    let decoded: AccountBalanceIntervals =
        minicbor::decode(&indefinite_in_a_map).expect("a map of indefinite intervals must decode");
    assert_eq!(decoded.len(), 2);
}

/// The bytes of a map form output with an address and a coin, ending with the given hex field.
fn output_ending_in(field: &str) -> Vec<u8> {
    hex::decode(format!("a300581d61{}0100{field}", "11".repeat(28))).unwrap()
}

#[test]
fn a_script_reference_in_tag_24_bytes_in_chunks_reads_as_the_joined_chunks() {
    let bytes = output_ending_in("03d8185f42820043820180ff");
    let TransactionOutput::PostAlonzo(output) = decode_all(&bytes) else {
        panic!("the output is a map");
    };
    let Some(CborWrap(ScriptRef::NativeScript(script))) = &output.script_ref else {
        panic!("the output holds a native script reference");
    };
    assert_eq!(**script, NativeScript::ScriptAll(vec![]));
    assert_eq!(script.raw_cbor(), [0x82, 0x01, 0x80]);
}

#[test]
fn an_inline_datum_in_tag_24_bytes_in_chunks_reads_as_the_joined_chunks() {
    let bytes = output_ending_in("028201d8185f41184118ff");
    let TransactionOutput::PostAlonzo(output) = decode_all(&bytes) else {
        panic!("the output is a map");
    };
    let Some(DatumOption::Data(CborWrap(data))) = output.datum_option.as_deref() else {
        panic!("the output holds an inline datum");
    };
    assert_eq!(data.raw_cbor(), [0x18, 0x18]);
}

#[test]
fn values_ending_in_an_absent_value_reencode_as_the_ledger_wrote_them() {
    use super::TransactionBody;

    for hex in [
        include_str!("../../../test_data/dijkstra-generated/body-certificates-ending-in-null.hex"),
        include_str!("../../../test_data/dijkstra-generated/body-governance-ending-in-null.hex"),
    ] {
        let bytes = hex::decode(hex).unwrap();
        let body: TransactionBody = minicbor::decode(&bytes).unwrap();
        assert_eq!(hex::encode(minicbor::to_vec(&body).unwrap()), hex);
    }
}

#[test]
fn an_account_balance_interval_is_two_elements_or_none() {
    let cases: &[(&str, &[u8])] = &[
        ("three element", &[0x83, 0x01, 0x02, 0x03]),
        ("one element", &[0x81, 0x01]),
        ("empty", &[0x80]),
        ("three element indefinite", &[0x9f, 0x01, 0x02, 0x03, 0xff]),
    ];

    for (name, bytes) in cases {
        let err = minicbor::decode::<AccountBalanceInterval>(bytes)
            .expect_err("an array that is not two elements must not decode");
        assert!(
            err.to_string().contains("account_balance_interval"),
            "the {name} array was refused for some other reason: {err}"
        );
    }
}

/// The bytes of one vector from `test_data/dijkstra-generated`.
fn generated(hex: &str) -> &'static [u8] {
    Box::leak(hex::decode(hex).unwrap().into_boxed_slice())
}

/// Whether a rational number equals `numerator / denominator` as a ratio.
fn same_ratio(found: &RationalNumber, numerator: u64, denominator: u64) -> bool {
    found.numerator as u128 * denominator as u128 == found.denominator as u128 * numerator as u128
}

#[test]
fn a_generated_parameter_update_keeps_the_keys_after_an_indefinite_rational() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/ppu-rational-indefinite.hex"
    ));
    let update: ProtocolParamUpdate = decode_all(bytes);

    assert_eq!(update.minfee_a, Some(0x30417a8beab11095));
    assert_eq!(update.minfee_b, Some(0x93d15ea0c1acc926));
    assert_eq!(update.max_block_body_size, Some(0x327f8f25));
    assert_eq!(update.max_transaction_size, Some(0x7f16cbc8));
    assert_eq!(update.max_block_header_size, Some(0x4a9f));
    assert_eq!(update.key_deposit, Some(0xd78ece0e55ae6876));
    assert_eq!(update.pool_deposit, Some(0xf20ce478efceddf0));
    assert_eq!(update.maximum_epoch, Some(0x13adde3c));
    assert_eq!(update.desired_number_of_stake_pools, Some(0x890a));
    assert!(same_ratio(
        update.pool_pledge_influence.as_ref().unwrap(),
        0x6e24f5aeed36f7f5,
        0xd81f3b4fc11e15ae
    ));
    assert!(same_ratio(
        update.expansion_rate.as_ref().unwrap(),
        251,
        832
    ));
    assert!(same_ratio(
        update.treasury_growth_rate.as_ref().unwrap(),
        0x555555555555540a,
        0x555555555555543d
    ));
    assert_eq!(update.ada_per_utxo_byte, Some(0xe242b5b210626137));
}

#[test]
fn a_generated_relay_in_an_indefinite_array_reads_to_its_break() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/relay-indefinite.hex"
    ));
    let relay: Relay = decode_all(bytes);

    assert_eq!(
        relay,
        Relay::MultiHostName("\u{241a}\u{3bdc1}\u{d0}".to_string())
    );
}

#[test]
fn a_generated_certificate_in_an_indefinite_array_reads_to_its_break() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-certificate-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let certificates: Vec<_> = body.certificates.unwrap().to_vec();
    assert_eq!(
        certificates,
        vec![Certificate::UpdateDRepCert(
            StakeCredential::ScriptHash(
                "931c0e475a84cfe718b21f9ae8224c5077671633d9f8cacff61e009b"
                    .parse()
                    .unwrap()
            ),
            None
        )]
    );
}

#[test]
fn a_generated_value_in_an_indefinite_array_reads_to_its_break() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-value-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let [TransactionOutput::Legacy(output)] = &body.outputs[..] else {
        panic!("the body holds one array form output");
    };
    let crate::alonzo::Value::Multiasset(coin, assets) = &output.amount else {
        panic!("the output value is a coin and assets");
    };
    assert_eq!(*coin, 18052182784416840275);
    let policy: crate::PolicyId = "a05a12f1f644247a57a10eec17c3f9752b30f44fbe49736dbc92c083"
        .parse()
        .unwrap();
    let names: Vec<_> = assets[&policy].iter().collect();
    assert_eq!(names.len(), 1);
    assert!(names[0].0.is_empty());
    assert_eq!(*names[0].1, 5424943601111550909);
}

#[test]
fn a_generated_transaction_in_an_indefinite_array_reads_to_its_break() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/tx-indefinite.hex"
    ));
    let tx: MempoolTransaction = decode_all(bytes);

    assert!(tx.is_valid_supplied);
    assert_eq!(tx.transaction_body.fee, 10309690930332875869);
    let [TransactionOutput::Legacy(output)] = &tx.transaction_body.outputs[..] else {
        panic!("the body holds one array form output");
    };
    let coin = match &output.amount {
        crate::alonzo::Value::Coin(coin) | crate::alonzo::Value::Multiasset(coin, _) => *coin,
    };
    assert_eq!(coin, 13818883891935063992);
    assert_eq!(
        tx.transaction_witness_set
            .vkeywitness
            .as_ref()
            .map(|w| w.len()),
        Some(2)
    );
    assert_eq!(
        tx.transaction_witness_set
            .plutus_v1_script
            .as_ref()
            .map(|s| s.len()),
        Some(1)
    );
    assert!(matches!(tx.auxiliary_data, crate::Nullable::Null));
}

#[test]
fn a_generated_constructor_102_in_an_indefinite_array_hashes_as_the_ledger_does() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/wits-constr-102-indefinite.hex"
    ));
    let witnesses: WitnessSet = decode_all(bytes);

    let datums = witnesses.plutus_data.unwrap();
    let hashes: Vec<String> = datums
        .iter()
        .map(|datum| Hasher::<256>::hash(datum.raw_cbor()).to_string())
        .collect();
    assert_eq!(
        hashes,
        [
            "f929da3fb67b303d9fd90a2fce58316023844d6b1f5d49fb399480f0f8e2f73e",
            "ee155ace9c40292074cb6aff8c9ccdd273c81648ff1149ef36bcea6ebb8a3e25",
        ]
    );
    let PlutusData::Constr(constr) = &*datums[0] else {
        panic!("the first datum is a constructor");
    };
    assert_eq!(constr.constr_index(), 1000);
    assert!(constr.fields.is_empty());
}

#[test]
fn a_generated_hard_fork_version_in_an_indefinite_array_decodes() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/proposal-hard-fork-indefinite-version.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let proposals: Vec<_> = body.proposal_procedures.unwrap().to_vec();
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].deposit, 15225768051747963167);
    assert_eq!(
        proposals[0].gov_action,
        GovAction::HardForkInitiation(None, (3, 2317795968))
    );
}

/// Provenance for this fixture is in `test_data/dijkstra-generated.md`.
const VERSION_INFO_BLOCK: &str =
    include_str!("../../../test_data/dijkstra-generated/block-header-version-info.hex");

/// The version info of the generated block's header, as hex.
const VERSION_INFO: &str = "821a3be658c11aeb03cba5";

fn generated_header_hex() -> String {
    let block = hex::decode(VERSION_INFO_BLOCK.trim()).unwrap();
    let mut d = minicbor::Decoder::new(&block);
    d.array().unwrap();
    let start = d.position();
    d.skip().unwrap();
    hex::encode(&block[start..d.position()])
}

#[test]
fn a_version_info_in_an_indefinite_array_reads_to_its_break() {
    let header = generated_header_hex();
    let bytes = hex::decode(header.replace(VERSION_INFO, "9f1a3be658c11aeb03cba5ff")).unwrap();
    let mut d = minicbor::Decoder::new(&bytes);
    let header: Header = d.decode().expect("an indefinite version info must decode");
    assert_eq!(d.position(), bytes.len());
    let info = &header.header_body.header_version_info;
    assert_eq!(info.highest_supported_major_version, 1004951745);
    assert_eq!(info.self_reported_software_tag, 3942894501);
}

#[test]
fn a_version_info_field_past_four_bytes_is_refused() {
    let header = generated_header_hex();
    assert_eq!(header.matches(VERSION_INFO).count(), 1);
    let at = header.find(VERSION_INFO).unwrap() / 2;

    let widest = hex::decode(header.replace(VERSION_INFO, "821affffffff1affffffff")).unwrap();
    minicbor::decode::<Header>(&widest).expect("both fields at u32::MAX must decode");

    for (field, info, position) in [
        (
            "highest_supported_major_version",
            "821b00000001000000001aeb03cba5",
            at + 1,
        ),
        (
            "self_reported_software_tag",
            "821a3be658c11b0000000100000000",
            at + 6,
        ),
    ] {
        let mutated = hex::decode(header.replace(VERSION_INFO, info)).unwrap();
        let err =
            minicbor::decode::<Header>(&mutated).expect_err("a field of 2^32 must not decode");
        assert_eq!(
            err.position(),
            Some(position),
            "{field} was refused somewhere else: {err}"
        );
    }
}

const HASH: &str = "581c11111111111111111111111111111111111111111111111111111111";
const HASH32: &str = "58201111111111111111111111111111111111111111111111111111111111111111";
const REWARD: &str = "581de111111111111111111111111111111111111111111111111111111111";

#[test]
fn a_gov_action_reads_either_length_form() {
    let id = format!("82{HASH32}00");
    let credential = format!("8200{HASH}");
    assert_reads_either_length_form::<GovAction>(&[
        format!("8400{id}a10001{HASH}"),
        format!("8301{id}820a00"),
        format!("8302a1{REWARD}01{HASH}"),
        format!("8203{id}"),
        format!("8504{id}81{credential}a1{credential}01d81e820102"),
        format!("8305{id}828260{HASH32}{HASH}"),
        "8106".to_string(),
    ]);
}

#[test]
fn a_script_reference_reads_either_length_form() {
    assert_reads_either_length_form::<ScriptRef>(&[
        format!("82008200{HASH}"),
        "82014100".to_string(),
        "82024100".to_string(),
        "82034100".to_string(),
        "82044100".to_string(),
    ]);
}

#[test]
fn a_native_script_reads_either_length_form() {
    let script = format!("8200{HASH}");
    assert_reads_either_length_form::<NativeScript>(&[
        script.clone(),
        format!("820181{script}"),
        "820280".to_string(),
        "83030180".to_string(),
        "820401".to_string(),
        "820501".to_string(),
        format!("82068201{HASH}"),
    ]);
}

#[test]
fn a_generated_credential_in_an_indefinite_array_decodes() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-credential-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    assert_eq!(
        body.certificates.unwrap().to_vec(),
        vec![Certificate::StakeDelegation(
            StakeCredential::ScriptHash(
                "17ab434af5e4d2fcc4815897879f52d2068af2dc2630974ac0333a2b"
                    .parse()
                    .unwrap()
            ),
            "bc7069ba4ab9909c4b1517f3bd9ccbb45b075569c163820971dbe63e"
                .parse()
                .unwrap(),
        )]
    );
}

#[test]
fn generated_dreps_in_indefinite_arrays_decode() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-drep-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    assert_eq!(
        body.certificates.unwrap().to_vec(),
        vec![
            Certificate::VoteRegDeleg(
                StakeCredential::AddrKeyhash(
                    "098118293e4e9f9862dd7a9e876d00ca97e3b98ead92b6a2e7c30dc9"
                        .parse()
                        .unwrap()
                ),
                DRep::NoConfidence,
                0x97a8a827c45150b1
            ),
            Certificate::VoteRegDeleg(
                StakeCredential::AddrKeyhash(
                    "b8f80a08bf5b6bad733522cd91768136b5aad289bff7a51d7d620508"
                        .parse()
                        .unwrap()
                ),
                DRep::Abstain,
                0x41a4ecaab467a454
            ),
        ]
    );
}

#[test]
fn generated_datum_options_in_indefinite_arrays_decode() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-datum-option-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let [
        TransactionOutput::PostAlonzo(hashed),
        TransactionOutput::PostAlonzo(inline),
    ] = &body.outputs[..]
    else {
        panic!("the body holds two map form outputs");
    };
    assert!(matches!(
        hashed.datum_option.as_deref(),
        Some(DatumOption::Hash(hash))
            if hash.to_string() == "f76479ff10b1f158e4b6c98049836b3bd0abe3fcceab1a5d646fdaa8f0d312fb"
    ));
    assert!(matches!(
        inline.datum_option.as_deref(),
        Some(DatumOption::Data(CborWrap(data))) if data.raw_cbor() == [0x80]
    ));
}

#[test]
fn a_generated_gov_action_in_an_indefinite_array_decodes() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-gov-action-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let proposals: Vec<_> = body.proposal_procedures.unwrap().to_vec();
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].deposit, 0x3092f0c34ad35adb);
    let account =
        hex::decode("f100020200000101010201000101010000010100000001010201000101").unwrap();
    assert_eq!(
        proposals[0].gov_action,
        GovAction::TreasuryWithdrawals([(account.into(), 0xa1d446b07e0bbe31)].into(), None)
    );
}

#[test]
fn a_generated_voter_in_an_indefinite_array_decodes() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-voter-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let voters: Vec<_> = body.voting_procedures.unwrap().into_keys().collect();
    assert_eq!(
        voters,
        vec![Voter::ConstitutionalCommitteeKey(
            "7ff244d677b8920e733c5117a58478eb164d06298ca4bde583ac1e76"
                .parse()
                .unwrap()
        )]
    );
}

#[test]
fn a_generated_guard_credential_in_an_indefinite_array_decodes() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-guard-credential-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let Some(Guards::Credentials(credentials)) = body.guards else {
        panic!("the body holds credential guards");
    };
    assert_eq!(
        credentials.to_vec(),
        vec![StakeCredential::AddrKeyhash(
            "b7fa435c83b33b9504b0aa55247460636800452cd4ed29cedd431dfe"
                .parse()
                .unwrap()
        )]
    );
}

#[test]
fn a_generated_script_reference_in_an_indefinite_array_decodes() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/body-script-ref-indefinite.hex"
    ));
    let body: TransactionBody = decode_all(bytes);

    let [TransactionOutput::PostAlonzo(output)] = &body.outputs[..] else {
        panic!("the body holds one map form output");
    };
    let Some(CborWrap(ScriptRef::NativeScript(script))) = &output.script_ref else {
        panic!("the output holds a native script reference");
    };
    assert_eq!(**script, NativeScript::InvalidHereafter(0x73e96a1328c7873b));
}

#[test]
fn generated_native_scripts_in_indefinite_arrays_decode() {
    let bytes = generated(include_str!(
        "../../../test_data/dijkstra-generated/wits-native-scripts-indefinite.hex"
    ));
    let witnesses: WitnessSet = decode_all(bytes);

    let scripts: Vec<NativeScript> = witnesses
        .native_script
        .unwrap()
        .to_vec()
        .into_iter()
        .map(KeepRaw::unwrap)
        .collect();
    assert_eq!(
        scripts,
        vec![
            NativeScript::InvalidHereafter(0x73e96a1328c7873b),
            NativeScript::ScriptAny(vec![
                NativeScript::InvalidHereafter(0x7b16eeee03a344c6),
                NativeScript::InvalidBefore(0xdc760102a6a9e550),
            ]),
            NativeScript::ScriptRequireGuard(StakeCredential::ScriptHash(
                "35315820fb38df0f2034fa91fed7a4199d1d4b2d1b0d2a165345e349"
                    .parse()
                    .unwrap()
            )),
        ]
    );
}

/// A path at which pallas reads a generated value differently from the ledger, and why that is accepted.
struct KnownDifference {
    value: &'static str,
    path: &'static str,
    reason: &'static str,
    accepted_by: &'static str,
}

/// The accepted differences between pallas's reading of a generated value and the ledger's.
const KNOWN_DIFFERENCES: &[KnownDifference] = &[];

const _: () = {
    let mut i = 0;
    while i < KNOWN_DIFFERENCES.len() {
        let known = &KNOWN_DIFFERENCES[i];
        assert!(
            !known.reason.is_empty() && !known.accepted_by.is_empty(),
            "a known difference names its reason and what accepted it"
        );
        i += 1;
    }
};

/// Ledger reading paths whose value pallas-primitives does not compute.
const UNCOMPUTED_PATHS: &[&str] = &["$.header.hash"];

/// Each generated value the ledger accepted, by name, from lines of a name and the value as hex.
fn generated_values(file: &'static str) -> BTreeMap<&'static str, &'static str> {
    file.lines()
        .map(|line| {
            line.split_once(' ')
                .unwrap_or_else(|| panic!("a name and a value on each line: {line}"))
        })
        .collect()
}

/// The ledger's leaves of each generated value, from the lines `dijkstra-generated-readings.sh` writes of a value's name, a path, a leaf's kind and the leaf.
fn generated_readings(file: &'static str) -> BTreeMap<&'static str, Vec<(String, Primitive)>> {
    let mut readings = BTreeMap::<_, Vec<_>>::new();
    for line in file.lines() {
        let mut fields = line.splitn(4, ' ');
        let (Some(name), Some(path), Some(kind)) = (fields.next(), fields.next(), fields.next())
        else {
            panic!("a name, a path and a leaf's kind on each line: {line}");
        };
        let path = ledger_path(path);
        let leaves = readings.entry(name).or_default();
        match (kind, fields.next()) {
            ("cbor", Some(leaf)) => {
                let bytes = hex::decode(leaf).unwrap();
                let mut d = minicbor::Decoder::new(&bytes);
                cbor_leaves(leaves, &path, &mut d);
                assert_eq!(d.position(), bytes.len(), "one CBOR item at {line}");
            }
            ("text", Some(leaf)) => leaves.push((path, Primitive::Text(leaf.to_string()))),
            ("bool", Some("true")) => leaves.push((path, Primitive::Bool(true))),
            ("bool", Some("false")) => leaves.push((path, Primitive::Bool(false))),
            ("null", None) => leaves.push((path, Primitive::Absent)),
            _ => panic!("a leaf of no known kind: {line}"),
        }
    }
    readings
}

/// A ledger reading path with each map key written as its primitive, or marked as composite.
fn ledger_path(path: &str) -> String {
    let mut written = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        let end = start + rest[start..].find('}').unwrap();
        written.push_str(&rest[..start]);
        let key = &rest[start + 1..end];
        if let Some(text) = key.strip_prefix('"').and_then(|key| key.strip_suffix('"')) {
            written.push_str(&format!("{{{}}}", Primitive::Text(text.to_string())));
        } else {
            let bytes = hex::decode(key).unwrap();
            let mut leaves = vec![];
            cbor_leaves(&mut leaves, "", &mut minicbor::Decoder::new(&bytes));
            match leaves.as_slice() {
                [(at, primitive)] if at.is_empty() => written.push_str(&format!("{{{primitive}}}")),
                _ => written.push_str(&format!("{{*{key}}}")),
            }
        }
        rest = &rest[end + 1..];
    }
    written.push_str(rest);
    written
}

/// Adds the primitives of one CBOR item at a path, an array's items at `[i]` below it.
fn cbor_leaves(leaves: &mut Vec<(String, Primitive)>, path: &str, d: &mut minicbor::Decoder) {
    use minicbor::data::Type;
    let primitive = match d.datatype().unwrap() {
        Type::Bool => Primitive::Bool(d.bool().unwrap()),
        Type::Null | Type::Undefined => {
            d.skip().unwrap();
            Primitive::Absent
        }
        Type::U8
        | Type::U16
        | Type::U32
        | Type::U64
        | Type::I8
        | Type::I16
        | Type::I32
        | Type::I64
        | Type::Int => Primitive::Int(i128::from(d.int().unwrap()).to_string()),
        Type::Bytes | Type::BytesIndef => Primitive::Bytes(cbor_bytes(d)),
        Type::String | Type::StringIndef => {
            Primitive::Text(d.str_iter().unwrap().map(Result::unwrap).collect())
        }
        Type::Tag => match d.tag().unwrap().as_u64() {
            2 => Primitive::Int(decimal(&cbor_bytes(d))),
            3 => Primitive::Int(negative_decimal(&cbor_bytes(d))),
            tag => panic!("a ledger leaf at {path} under CBOR tag {tag}"),
        },
        Type::Array | Type::ArrayIndef => {
            let length = d.array().unwrap();
            let mut i = 0;
            while match length {
                Some(length) => i < length,
                None => d.datatype().unwrap() != Type::Break,
            } {
                cbor_leaves(leaves, &format!("{path}[{i}]"), d);
                i += 1;
            }
            if length.is_none() {
                d.set_position(d.position() + 1);
            }
            return;
        }
        other => panic!("a ledger leaf at {path} of CBOR type {other}"),
    };
    leaves.push((path.to_string(), primitive));
}

/// The bytes of a CBOR byte string, its chunks joined.
fn cbor_bytes(d: &mut minicbor::Decoder) -> Vec<u8> {
    d.bytes_iter()
        .unwrap()
        .flat_map(Result::unwrap)
        .copied()
        .collect()
}

/// The ledger commit `dijkstra-generated.md` gives for the values the ledger read.
fn generated_readings_commit() -> Option<&'static str> {
    let generated_md = include_str!("../../../test_data/dijkstra-generated.md");
    let row = generated_md
        .lines()
        .skip_while(|line| *line != "## Values the ledger read")
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .find(|line| line.starts_with("| ledger commit |"))?;
    row.split('`').nth(1)
}

/// A leaf of a reading as a primitive value, an integer held in decimal.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Primitive {
    Absent,
    Bool(bool),
    Int(String),
    Bytes(Vec<u8>),
    Text(String),
}

impl std::fmt::Display for Primitive {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Primitive::Absent => write!(f, "null"),
            Primitive::Bool(value) => write!(f, "{value}"),
            Primitive::Int(value) => write!(f, "{value}"),
            Primitive::Bytes(value) => write!(f, "h'{}'", hex::encode(value)),
            Primitive::Text(value) => write!(f, "{value:?}"),
        }
    }
}

/// A value the ledger's reading gives as one leaf, read as a primitive.
trait Leaf {
    fn primitive(&self) -> Primitive;
}

impl<T: Leaf + ?Sized> Leaf for &T {
    fn primitive(&self) -> Primitive {
        (**self).primitive()
    }
}

impl<T: Leaf> Leaf for Option<T> {
    fn primitive(&self) -> Primitive {
        self.as_ref().map_or(Primitive::Absent, Leaf::primitive)
    }
}

impl Leaf for bool {
    fn primitive(&self) -> Primitive {
        Primitive::Bool(*self)
    }
}

impl Leaf for str {
    fn primitive(&self) -> Primitive {
        Primitive::Text(self.to_string())
    }
}

impl Leaf for String {
    fn primitive(&self) -> Primitive {
        Primitive::Text(self.clone())
    }
}

impl Leaf for Bytes {
    fn primitive(&self) -> Primitive {
        Primitive::Bytes(self.to_vec())
    }
}

impl<const N: usize> Leaf for Hash<N> {
    fn primitive(&self) -> Primitive {
        Primitive::Bytes(self.to_vec())
    }
}

impl Leaf for u8 {
    fn primitive(&self) -> Primitive {
        Primitive::Int(self.to_string())
    }
}

impl Leaf for u32 {
    fn primitive(&self) -> Primitive {
        Primitive::Int(self.to_string())
    }
}

impl Leaf for u64 {
    fn primitive(&self) -> Primitive {
        Primitive::Int(self.to_string())
    }
}

impl Leaf for pallas_codec::utils::Int {
    fn primitive(&self) -> Primitive {
        Primitive::Int(i128::from(*self).to_string())
    }
}

impl Leaf for pallas_codec::utils::PositiveCoin {
    fn primitive(&self) -> Primitive {
        u64::from(*self).primitive()
    }
}

impl Leaf for crate::NonZeroInt {
    fn primitive(&self) -> Primitive {
        Primitive::Int(i64::from(*self).to_string())
    }
}

impl Leaf for crate::NetworkId {
    fn primitive(&self) -> Primitive {
        u8::from(*self).primitive()
    }
}

impl Leaf for BigInt {
    fn primitive(&self) -> Primitive {
        Primitive::Int(integer_text(self))
    }
}

/// The leaves of a value as pallas reads it, each a path from the root and a primitive.
#[derive(Default)]
struct Reading {
    leaves: Vec<(String, Primitive)>,
    entries: usize,
}

impl Reading {
    fn leaf(&mut self, path: String, value: impl Leaf) {
        self.leaves.push((path, value.primitive()));
    }

    fn absent(&mut self, path: String) {
        self.leaves.push((path, Primitive::Absent));
    }

    fn set(&mut self, path: &str, items: impl IntoIterator<Item = impl Leaf>) {
        for item in items {
            self.leaf(format!("{path}[]"), item);
        }
    }

    fn map(&mut self, path: &str, entries: impl IntoIterator<Item = (impl Leaf, impl Leaf)>) {
        for (key, value) in entries {
            self.leaf(format!("{path}{{{}}}", key.primitive()), value);
        }
    }

    fn entry(&mut self, path: &str) -> String {
        self.entries += 1;
        format!("{path}{{*{}}}", self.entries)
    }
}

/// The leaves with each entry under a composite key renamed by a hash of the entry's own leaves.
fn by_content(leaves: Vec<(String, Primitive)>) -> Vec<(String, Primitive)> {
    let mut named = vec![];
    let mut entries = BTreeMap::<_, Vec<_>>::new();
    for (path, value) in leaves {
        match path.find("{*") {
            None => named.push((path, value)),
            Some(start) => {
                let end = start + path[start..].find('}').unwrap();
                entries
                    .entry((path[..start].to_string(), path[start..=end].to_string()))
                    .or_default()
                    .push((path[end + 1..].to_string(), value));
            }
        }
    }
    for ((prefix, _), leaves) in entries {
        let mut leaves = by_content(leaves);
        leaves.sort();
        let id = Hasher::<256>::hash(format!("{leaves:?}").as_bytes());
        let id = &hex::encode(id)[..16];
        named.extend(
            leaves
                .into_iter()
                .map(|(path, value)| (format!("{prefix}{{={id}}}{path}"), value)),
        );
    }
    named
}

/// A natural number of big endian bytes, in decimal.
fn decimal(bytes: &[u8]) -> String {
    let mut digits = vec![0u8];
    for byte in bytes {
        let mut carry = *byte as u32;
        for digit in digits.iter_mut() {
            let value = *digit as u32 * 256 + carry;
            *digit = (value % 10) as u8;
            carry = value / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }
    digits.iter().rev().map(|digit| digit.to_string()).collect()
}

/// A negative integer, from the big endian bytes of its magnitude less one, in decimal.
fn negative_decimal(bytes: &[u8]) -> String {
    let mut plus_one = bytes.to_vec();
    for byte in plus_one.iter_mut().rev() {
        let (sum, overflow) = byte.overflowing_add(1);
        *byte = sum;
        if !overflow {
            break;
        }
    }
    if plus_one.iter().all(|byte| *byte == 0) {
        plus_one.insert(0, 1);
    }
    format!("-{}", decimal(&plus_one))
}

/// A Plutus integer in decimal.
fn integer_text(value: &BigInt) -> String {
    match value {
        BigInt::Int(int) => i128::from(*int).to_string(),
        BigInt::BigUInt(bytes) => decimal(bytes),
        BigInt::BigNInt(bytes) => negative_decimal(bytes),
    }
}

/// The constructor index of a Plutus constructor, from its tag.
fn constructor_index(tag: u64, any_constructor: Option<u64>) -> u64 {
    match tag {
        121..=127 => tag - 121,
        1280..=1400 => tag - 1280 + 7,
        _ => any_constructor.unwrap_or_else(|| panic!("constructor tag {tag} holds no index")),
    }
}

/// Adds the leaves of Plutus data at a path.
fn read_data(r: &mut Reading, path: &str, data: &PlutusData) {
    match data {
        PlutusData::Constr(Constr {
            tag,
            any_constructor,
            fields,
        }) => {
            r.leaf(format!("{path}.tag"), "constr");
            r.leaf(
                format!("{path}.ix"),
                constructor_index(*tag, *any_constructor).to_string(),
            );
            for (i, field) in fields.iter().enumerate() {
                read_data(r, &format!("{path}.fields[{i}]"), field);
            }
        }
        PlutusData::Map(entries) => {
            r.leaf(format!("{path}.tag"), "map");
            for (i, (key, value)) in entries.iter().enumerate() {
                read_data(r, &format!("{path}.entries[{i}][0]"), key);
                read_data(r, &format!("{path}.entries[{i}][1]"), value);
            }
        }
        PlutusData::Array(items) => {
            r.leaf(format!("{path}.tag"), "list");
            for (i, item) in items.iter().enumerate() {
                read_data(r, &format!("{path}.items[{i}]"), item);
            }
        }
        PlutusData::BigInt(value) => {
            r.leaf(format!("{path}.tag"), "int");
            r.leaf(format!("{path}.v"), integer_text(value));
        }
        PlutusData::BoundedBytes(bytes) => {
            r.leaf(format!("{path}.tag"), "bytes");
            r.leaf(format!("{path}.v"), hex::encode(&**bytes));
        }
    }
}

/// Adds the leaves of a Plutus integer at a path.
fn read_data_int(r: &mut Reading, path: &str, value: impl ToString) {
    r.leaf(format!("{path}.tag"), "int");
    r.leaf(format!("{path}.v"), value.to_string());
}

/// Adds the leaves of a Plutus list at a path, each item by the given reader.
fn read_data_list<T>(
    r: &mut Reading,
    path: &str,
    items: impl IntoIterator<Item = T>,
    mut read: impl FnMut(&mut Reading, &str, T),
) {
    r.leaf(format!("{path}.tag"), "list");
    for (i, item) in items.into_iter().enumerate() {
        read(r, &format!("{path}.items[{i}]"), item);
    }
}

/// The numerator and denominator of a rational in lowest terms.
fn lowest_terms(ratio: &RationalNumber) -> [u64; 2] {
    let (mut a, mut b) = (ratio.numerator, ratio.denominator);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let divisor = a.max(1);
    [ratio.numerator / divisor, ratio.denominator / divisor]
}

/// Adds the leaves of a rational as the ledger's Plutus data of it, a list of its numerator and denominator in lowest terms.
fn read_data_ratio(r: &mut Reading, path: &str, ratio: &RationalNumber) {
    read_data_list(r, path, lowest_terms(ratio), read_data_int);
}

/// Adds the leaves of a Plutus constructor at a path, its fields by the given reader.
fn read_data_constr(r: &mut Reading, path: &str, ix: u64, read: impl FnOnce(&mut Reading, &str)) {
    r.leaf(format!("{path}.tag"), "constr");
    r.leaf(format!("{path}.ix"), ix.to_string());
    read(r, &format!("{path}.fields[0]"));
}

/// Adds the leaves of a parameter update, each field set under its name in the ledger's parameter list with the ledger's Plutus data of its value.
fn read_parameter_update(r: &mut Reading, path: &str, update: &ProtocolParamUpdate) {
    let ProtocolParamUpdate {
        minfee_a,
        minfee_b,
        max_block_body_size,
        max_transaction_size,
        max_block_header_size,
        key_deposit,
        pool_deposit,
        maximum_epoch,
        desired_number_of_stake_pools,
        pool_pledge_influence,
        expansion_rate,
        treasury_growth_rate,
        min_pool_cost,
        ada_per_utxo_byte,
        cost_models_for_script_languages,
        execution_costs,
        max_tx_ex_units,
        max_block_ex_units,
        max_value_size,
        collateral_percentage,
        max_collateral_inputs,
        pool_voting_thresholds,
        drep_voting_thresholds,
        min_committee_size,
        committee_term_limit,
        governance_action_validity_period,
        governance_action_deposit,
        drep_deposit,
        drep_inactivity_period,
        minfee_refscript_cost_per_byte,
        max_ref_script_size_per_block,
        max_ref_script_size_per_tx,
        ref_script_cost_stride,
        ref_script_cost_multiplier,
        max_pledge_leverage,
        min_pool_margin,
        leios_announcement_period_length,
        leios_vote_period_length,
        leios_diffusion_period_length,
        leios_committee_size,
        leios_quorum_stake_threshold,
        max_endorser_block_references_size,
        max_endorser_block_txs_size,
        max_endorser_block_execution_units,
        max_ref_script_size_per_endorser_block,
        peras_min_candidate_block_age,
        peras_healing_factor,
        peras_cert_boost,
        peras_target_committee_size,
        peras_bootstrap_round,
        peras_quorum_threshold_safety_margin,
        ref_inputs_cost_per_multi_asset_byte,
        ref_inputs_cost_per_datum_byte,
    } = update;
    let ints = [
        ("txFeePerByte", minfee_a),
        ("txFeeFixed", minfee_b),
        ("maxBlockBodySize", max_block_body_size),
        ("maxTxSize", max_transaction_size),
        ("maxBlockHeaderSize", max_block_header_size),
        ("stakeAddressDeposit", key_deposit),
        ("stakePoolDeposit", pool_deposit),
        ("poolRetireMaxEpoch", maximum_epoch),
        ("stakePoolTargetNum", desired_number_of_stake_pools),
        ("minPoolCost", min_pool_cost),
        ("utxoCostPerByte", ada_per_utxo_byte),
        ("maxValueSize", max_value_size),
        ("collateralPercentage", collateral_percentage),
        ("maxCollateralInputs", max_collateral_inputs),
        ("committeeMinSize", min_committee_size),
        ("committeeMaxTermLength", committee_term_limit),
        ("govActionLifetime", governance_action_validity_period),
        ("govActionDeposit", governance_action_deposit),
        ("dRepDeposit", drep_deposit),
        ("dRepActivity", drep_inactivity_period),
        ("maxRefScriptSizePerBlock", max_ref_script_size_per_block),
        ("maxRefScriptSizePerTx", max_ref_script_size_per_tx),
        ("refScriptCostStride", ref_script_cost_stride),
        (
            "leiosAnnouncementPeriodLength",
            leios_announcement_period_length,
        ),
        ("leiosVotePeriodLength", leios_vote_period_length),
        ("leiosDiffusionPeriodLength", leios_diffusion_period_length),
        ("leiosCommitteeSize", leios_committee_size),
        (
            "maxEndorserBlockReferencesSize",
            max_endorser_block_references_size,
        ),
        ("maxEndorserBlockTxsSize", max_endorser_block_txs_size),
        (
            "maxRefScriptSizePerEndorserBlock",
            max_ref_script_size_per_endorser_block,
        ),
        ("perasMinCandidateBlockAge", peras_min_candidate_block_age),
        ("perasCertBoost", peras_cert_boost),
        ("perasTargetCommitteeSize", peras_target_committee_size),
        (
            "refInputsCostPerMultiAssetByte",
            ref_inputs_cost_per_multi_asset_byte,
        ),
        ("refInputsCostPerDatumByte", ref_inputs_cost_per_datum_byte),
    ];
    for (name, value) in ints {
        if let Some(value) = value {
            read_data_int(r, &format!("{path}.{name}"), value);
        }
    }
    let ratios = [
        ("poolPledgeInfluence", pool_pledge_influence),
        ("monetaryExpansion", expansion_rate),
        ("treasuryCut", treasury_growth_rate),
        ("minFeeRefScriptCostPerByte", minfee_refscript_cost_per_byte),
        ("refScriptCostMultiplier", ref_script_cost_multiplier),
        ("minPoolMargin", min_pool_margin),
        ("leiosQuorumStakeThreshold", leios_quorum_stake_threshold),
        ("perasHealingFactor", peras_healing_factor),
        (
            "perasQuorumThresholdSafetyMargin",
            peras_quorum_threshold_safety_margin,
        ),
    ];
    for (name, value) in ratios {
        if let Some(value) = value {
            read_data_ratio(r, &format!("{path}.{name}"), value);
        }
    }
    let units = [
        ("maxTxExecutionUnits", max_tx_ex_units),
        ("maxBlockExecutionUnits", max_block_ex_units),
        (
            "maxEndorserBlockExecutionUnits",
            max_endorser_block_execution_units,
        ),
    ];
    for (name, value) in units {
        if let Some(units) = value {
            read_data_list(
                r,
                &format!("{path}.{name}"),
                [units.mem, units.steps],
                read_data_int,
            );
        }
    }
    if let Some(models) = cost_models_for_script_languages {
        let CostModels {
            plutus_v1,
            plutus_v2,
            plutus_v3,
            plutus_v4,
            unknown,
        } = models;
        let named = [
            (0, plutus_v1),
            (1, plutus_v2),
            (2, plutus_v3),
            (3, plutus_v4),
        ];
        let entries = named
            .into_iter()
            .filter_map(|(language, model)| Some((language, model.as_ref()?)))
            .chain(unknown.iter().map(|(language, model)| (*language, model)));
        r.leaf(format!("{path}.costModels.tag"), "map");
        for (i, (language, model)) in entries.enumerate() {
            read_data_int(r, &format!("{path}.costModels.entries[{i}][0]"), language);
            read_data_list(
                r,
                &format!("{path}.costModels.entries[{i}][1]"),
                model,
                read_data_int,
            );
        }
    }
    if let Some(prices) = execution_costs {
        read_data_list(
            r,
            &format!("{path}.executionUnitPrices"),
            [&prices.mem_price, &prices.step_price],
            read_data_ratio,
        );
    }
    if let Some(t) = pool_voting_thresholds {
        read_data_list(
            r,
            &format!("{path}.poolVotingThresholds"),
            [
                &t.motion_no_confidence,
                &t.committee_normal,
                &t.committee_no_confidence,
                &t.hard_fork_initiation,
                &t.security_voting_threshold,
            ],
            read_data_ratio,
        );
    }
    if let Some(t) = drep_voting_thresholds {
        read_data_list(
            r,
            &format!("{path}.dRepVotingThresholds"),
            [
                &t.motion_no_confidence,
                &t.committee_normal,
                &t.committee_no_confidence,
                &t.update_constitution,
                &t.hard_fork_initiation,
                &t.pp_network_group,
                &t.pp_economic_group,
                &t.pp_technical_group,
                &t.pp_governance_group,
                &t.treasury_withdrawal,
            ],
            read_data_ratio,
        );
    }
    let absent = |r: &mut Reading, name: &str| {
        r.leaf(format!("{path}.{name}.tag"), "constr");
        r.leaf(format!("{path}.{name}.ix"), "1");
    };
    match max_pledge_leverage {
        Some(Nullable::Some(ratio)) => {
            read_data_constr(r, &format!("{path}.maxPledgeLeverage"), 0, |r, field| {
                read_data_ratio(r, field, ratio)
            })
        }
        Some(_) => absent(r, "maxPledgeLeverage"),
        None => {}
    }
    match peras_bootstrap_round {
        Some(Nullable::Some(round)) => {
            read_data_constr(r, &format!("{path}.perasBootstrapRound"), 0, |r, field| {
                read_data_int(r, field, round)
            })
        }
        Some(_) => absent(r, "perasBootstrapRound"),
        None => {}
    }
}

/// Adds the leaves of a native script at a path.
fn read_native_script(r: &mut Reading, path: &str, script: &NativeScript) {
    let scripts = |r: &mut Reading, tag: &str, scripts: &[NativeScript]| {
        r.leaf(format!("{path}.tag"), tag);
        for (i, script) in scripts.iter().enumerate() {
            read_native_script(r, &format!("{path}.scripts[{i}]"), script);
        }
    };
    match script {
        NativeScript::ScriptPubkey(hash) => {
            r.leaf(format!("{path}.tag"), "sig");
            r.leaf(format!("{path}.hash"), hash);
        }
        NativeScript::ScriptAll(all) => scripts(r, "all", all),
        NativeScript::ScriptAny(any) => scripts(r, "any", any),
        NativeScript::ScriptNOfK(m, of) => {
            scripts(r, "m_of", of);
            r.leaf(format!("{path}.m"), m.to_string());
        }
        NativeScript::InvalidBefore(slot) => {
            r.leaf(format!("{path}.tag"), "start");
            r.leaf(format!("{path}.slot"), slot);
        }
        NativeScript::InvalidHereafter(slot) => {
            r.leaf(format!("{path}.tag"), "expire");
            r.leaf(format!("{path}.slot"), slot);
        }
        NativeScript::ScriptRequireGuard(credential) => {
            r.leaf(format!("{path}.tag"), "guard");
            read_credential(r, &format!("{path}.cred"), credential);
        }
    }
}

/// Adds the leaves of a Plutus script of a version at a path.
fn read_plutus_script<const VERSION: usize>(r: &mut Reading, path: &str, script: &[u8]) {
    r.leaf(format!("{path}.tag"), format!("plutus_v{VERSION}"));
    r.leaf(format!("{path}.bytes"), hex::encode(script));
}

/// Adds the leaves of an output's reference script at a path.
fn read_script_ref(r: &mut Reading, path: &str, script: &ScriptRef) {
    match script {
        ScriptRef::NativeScript(script) => {
            r.leaf(format!("{path}.tag"), "native");
            read_native_script(r, &format!("{path}.script"), script);
        }
        ScriptRef::PlutusV1Script(script) => read_plutus_script::<1>(r, path, &script.0),
        ScriptRef::PlutusV2Script(script) => read_plutus_script::<2>(r, path, &script.0),
        ScriptRef::PlutusV3Script(script) => read_plutus_script::<3>(r, path, &script.0),
        ScriptRef::PlutusV4Script(script) => read_plutus_script::<4>(r, path, &script.0),
    }
}

/// Adds the leaves of a transaction output at a path.
fn read_output(r: &mut Reading, path: &str, output: &TransactionOutput) {
    match output {
        TransactionOutput::Legacy(output) => {
            let LegacyTransactionOutput {
                address,
                amount,
                datum_hash,
            } = &**output;
            r.leaf(format!("{path}.address"), address);
            match amount {
                crate::alonzo::Value::Coin(coin) => r.leaf(format!("{path}.coin"), coin),
                crate::alonzo::Value::Multiasset(coin, assets) => {
                    r.leaf(format!("{path}.coin"), coin);
                    for (policy, assets) in assets {
                        r.map(&format!("{path}.assets{{{}}}", policy.primitive()), assets);
                    }
                }
            }
            match datum_hash {
                Some(hash) => {
                    r.leaf(format!("{path}.datum.tag"), "hash");
                    r.leaf(format!("{path}.datum.hash"), hash);
                }
                None => r.absent(format!("{path}.datum")),
            }
            r.absent(format!("{path}.script"));
        }
        TransactionOutput::PostAlonzo(output) => {
            let PostAlonzoTransactionOutput {
                address,
                value,
                datum_option,
                script_ref,
            } = &**output;
            r.leaf(format!("{path}.address"), address);
            match value {
                Value::Coin(coin) => r.leaf(format!("{path}.coin"), coin),
                Value::Multiasset(coin, assets) => {
                    r.leaf(format!("{path}.coin"), coin);
                    for (policy, assets) in assets {
                        r.map(&format!("{path}.assets{{{}}}", policy.primitive()), assets);
                    }
                }
            }
            match datum_option.as_deref() {
                Some(DatumOption::Hash(hash)) => {
                    r.leaf(format!("{path}.datum.tag"), "hash");
                    r.leaf(format!("{path}.datum.hash"), hash);
                }
                Some(DatumOption::Data(CborWrap(data))) => {
                    r.leaf(format!("{path}.datum.tag"), "inline");
                    read_data(r, &format!("{path}.datum.data"), data);
                }
                None => r.absent(format!("{path}.datum")),
            }
            match script_ref {
                Some(CborWrap(script)) => read_script_ref(r, &format!("{path}.script"), script),
                None => r.absent(format!("{path}.script")),
            }
        }
    }
}

/// Adds the leaves of a credential at a path.
fn read_credential(r: &mut Reading, path: &str, credential: &StakeCredential) {
    let (tag, hash) = match credential {
        StakeCredential::AddrKeyhash(hash) => ("key", hash),
        StakeCredential::ScriptHash(hash) => ("script", hash),
    };
    r.leaf(format!("{path}.tag"), tag);
    r.leaf(format!("{path}.hash"), hash);
}

/// Adds the leaves of each element of a set of composite values, each under its own entry.
fn read_keyed<'a, T: 'a>(
    r: &mut Reading,
    path: &str,
    items: impl IntoIterator<Item = &'a T>,
    read: impl Fn(&mut Reading, &str, &T),
) {
    for item in items {
        let entry = r.entry(path);
        read(r, &entry, item);
    }
}

/// Adds the leaves of each entry of a map with composite keys, its key and its value, each under its own entry.
fn read_keyed_map<'a, K: 'a, V: 'a>(
    r: &mut Reading,
    path: &str,
    entries: impl IntoIterator<Item = (&'a K, &'a V)>,
    read_key: impl Fn(&mut Reading, &str, &K),
    read_value: impl Fn(&mut Reading, &str, &V),
) {
    for (key, value) in entries {
        let entry = r.entry(path);
        read_key(r, &format!("{entry}.key"), key);
        read_value(r, &format!("{entry}.value"), value);
    }
}

/// Adds the leaves of a transaction input at a path.
fn read_input(r: &mut Reading, path: &str, input: &TransactionInput) {
    r.leaf(format!("{path}.tx"), input.transaction_id);
    r.leaf(format!("{path}.index"), input.index.to_string());
}

/// Adds the leaves of a rational at a path, its numerator and denominator in lowest terms.
fn read_ratio(r: &mut Reading, path: &str, ratio: &RationalNumber) {
    let [numerator, denominator] = lowest_terms(ratio);
    r.leaf(format!("{path}.numerator"), numerator.to_string());
    r.leaf(format!("{path}.denominator"), denominator.to_string());
}

/// Adds the leaves of an anchor at a path.
fn read_anchor(r: &mut Reading, path: &str, anchor: &Anchor) {
    r.leaf(format!("{path}.url"), &anchor.url);
    r.leaf(format!("{path}.hash"), anchor.content_hash);
}

/// Adds the leaves of an optional anchor at a path.
fn read_optional_anchor(r: &mut Reading, path: &str, anchor: &Option<Anchor>) {
    match anchor {
        Some(anchor) => read_anchor(r, path, anchor),
        None => r.absent(path.to_string()),
    }
}

/// Adds the leaves of a governance action id at a path.
fn read_action_id(r: &mut Reading, path: &str, id: &GovActionId) {
    r.leaf(format!("{path}.tx"), id.transaction_id);
    r.leaf(format!("{path}.index"), id.action_index.to_string());
}

/// Adds the leaves of an optional governance action id at a path.
fn read_previous(r: &mut Reading, path: &str, id: &Option<GovActionId>) {
    match id {
        Some(id) => read_action_id(r, path, id),
        None => r.absent(path.to_string()),
    }
}

/// Adds the leaves of a delegate representative at a path.
fn read_drep(r: &mut Reading, path: &str, drep: &DRep) {
    match drep {
        DRep::Key(hash) => {
            r.leaf(format!("{path}.tag"), "key");
            r.leaf(format!("{path}.hash"), hash);
        }
        DRep::Script(hash) => {
            r.leaf(format!("{path}.tag"), "script");
            r.leaf(format!("{path}.hash"), hash);
        }
        DRep::Abstain => r.leaf(format!("{path}.tag"), "abstain"),
        DRep::NoConfidence => r.leaf(format!("{path}.tag"), "no_confidence"),
    }
}

/// Adds the leaves of a relay at a path.
fn read_relay(r: &mut Reading, path: &str, relay: &Relay) {
    let port = |r: &mut Reading, port: &Option<u32>| match port {
        Some(port) => r.leaf(format!("{path}.port"), port.to_string()),
        None => r.absent(format!("{path}.port")),
    };
    match relay {
        Relay::SingleHostAddr(p, ipv4, ipv6) => {
            r.leaf(format!("{path}.tag"), "addr");
            port(r, p);
            r.leaf(format!("{path}.ipv4"), ipv4.as_ref());
            r.leaf(format!("{path}.ipv6"), ipv6.as_ref());
        }
        Relay::SingleHostName(p, name) => {
            r.leaf(format!("{path}.tag"), "name");
            port(r, p);
            r.leaf(format!("{path}.dns"), name);
        }
        Relay::MultiHostName(name) => {
            r.leaf(format!("{path}.tag"), "multi");
            r.leaf(format!("{path}.dns"), name);
        }
    }
}

/// Adds the leaves of a certificate at a path, by the fields the ledger's certificate of that kind holds.
fn read_certificate(r: &mut Reading, path: &str, certificate: &Certificate) {
    let tag = |r: &mut Reading, tag: &str| r.leaf(format!("{path}.tag"), tag);
    let cred = |r: &mut Reading, name: &str, cred: &StakeCredential| {
        read_credential(r, &format!("{path}.{name}"), cred)
    };
    let delegatee = |r: &mut Reading, pool: Option<&Hash<28>>, drep: Option<&DRep>| {
        r.leaf(format!("{path}.pool"), pool);
        match drep {
            Some(drep) => read_drep(r, &format!("{path}.drep"), drep),
            None => r.absent(format!("{path}.drep")),
        }
    };
    match certificate {
        Certificate::PoolRegistration {
            operator,
            vrf_keyhash,
            bls_key,
            pledge,
            cost,
            margin,
            reward_account,
            pool_owners,
            relays,
            pool_metadata,
        } => {
            tag(r, "pool_reg");
            r.leaf(format!("{path}.operator"), operator);
            r.leaf(format!("{path}.vrf"), vrf_keyhash);
            match bls_key {
                Some(Nullable::Some(key)) => {
                    r.leaf(format!("{path}.bls.key"), &key.bls_pubkey);
                    r.leaf(format!("{path}.bls.proof"), &key.bls_possession_proof);
                }
                _ => r.absent(format!("{path}.bls")),
            }
            r.leaf(format!("{path}.pledge"), pledge);
            r.leaf(format!("{path}.cost"), cost);
            read_ratio(r, &format!("{path}.margin"), margin);
            r.leaf(format!("{path}.account"), reward_account);
            r.set(&format!("{path}.owners"), pool_owners);
            for (i, relay) in relays.iter().enumerate() {
                read_relay(r, &format!("{path}.relays[{i}]"), relay);
            }
            match pool_metadata {
                Some(metadata) => {
                    r.leaf(format!("{path}.metadata.url"), &metadata.url);
                    r.leaf(format!("{path}.metadata.hash"), &metadata.hash);
                }
                None => r.absent(format!("{path}.metadata")),
            }
        }
        Certificate::PoolRetirement(pool, epoch) => {
            tag(r, "pool_retire");
            r.leaf(format!("{path}.pool"), pool);
            r.leaf(format!("{path}.epoch"), epoch);
        }
        Certificate::Reg(credential, deposit) => {
            tag(r, "reg");
            cred(r, "cred", credential);
            r.leaf(format!("{path}.deposit"), deposit);
        }
        Certificate::UnReg(credential, refund) => {
            tag(r, "unreg");
            cred(r, "cred", credential);
            r.leaf(format!("{path}.refund"), refund);
        }
        Certificate::StakeDelegation(credential, pool) => {
            tag(r, "deleg");
            cred(r, "cred", credential);
            delegatee(r, Some(pool), None);
        }
        Certificate::VoteDeleg(credential, drep) => {
            tag(r, "deleg");
            cred(r, "cred", credential);
            delegatee(r, None, Some(drep));
        }
        Certificate::StakeVoteDeleg(credential, pool, drep) => {
            tag(r, "deleg");
            cred(r, "cred", credential);
            delegatee(r, Some(pool), Some(drep));
        }
        Certificate::StakeRegDeleg(credential, pool, deposit) => {
            tag(r, "reg_deleg");
            cred(r, "cred", credential);
            delegatee(r, Some(pool), None);
            r.leaf(format!("{path}.deposit"), deposit);
        }
        Certificate::VoteRegDeleg(credential, drep, deposit) => {
            tag(r, "reg_deleg");
            cred(r, "cred", credential);
            delegatee(r, None, Some(drep));
            r.leaf(format!("{path}.deposit"), deposit);
        }
        Certificate::StakeVoteRegDeleg(credential, pool, drep, deposit) => {
            tag(r, "reg_deleg");
            cred(r, "cred", credential);
            delegatee(r, Some(pool), Some(drep));
            r.leaf(format!("{path}.deposit"), deposit);
        }
        Certificate::AuthCommitteeHot(cold, hot) => {
            tag(r, "auth_committee_hot");
            cred(r, "cold", cold);
            cred(r, "hot", hot);
        }
        Certificate::ResignCommitteeCold(cold, anchor) => {
            tag(r, "resign_committee_cold");
            cred(r, "cold", cold);
            read_optional_anchor(r, &format!("{path}.anchor"), anchor);
        }
        Certificate::RegDRepCert(credential, deposit, anchor) => {
            tag(r, "reg_drep");
            cred(r, "cred", credential);
            r.leaf(format!("{path}.deposit"), deposit);
            read_optional_anchor(r, &format!("{path}.anchor"), anchor);
        }
        Certificate::UnRegDRepCert(credential, refund) => {
            tag(r, "unreg_drep");
            cred(r, "cred", credential);
            r.leaf(format!("{path}.refund"), refund);
        }
        Certificate::UpdateDRepCert(credential, anchor) => {
            tag(r, "update_drep");
            cred(r, "cred", credential);
            read_optional_anchor(r, &format!("{path}.anchor"), anchor);
        }
    }
}

/// Adds the leaves of a governance action at a path, by the fields the ledger's action of that kind holds.
fn read_action(r: &mut Reading, path: &str, action: &GovAction) {
    let tag = |r: &mut Reading, tag: &str| r.leaf(format!("{path}.tag"), tag);
    let previous =
        |r: &mut Reading, id: &Option<GovActionId>| read_previous(r, &format!("{path}.prev"), id);
    match action {
        GovAction::ParameterChange(prev, update, policy) => {
            tag(r, "parameter_change");
            previous(r, prev);
            read_parameter_update(r, &format!("{path}.update"), update);
            r.leaf(format!("{path}.policy"), policy.as_ref());
        }
        GovAction::HardForkInitiation(prev, (major, minor)) => {
            tag(r, "hard_fork");
            previous(r, prev);
            r.leaf(format!("{path}.major"), major);
            r.leaf(format!("{path}.minor"), minor.to_string());
        }
        GovAction::TreasuryWithdrawals(withdrawals, policy) => {
            tag(r, "treasury_withdrawals");
            r.map(&format!("{path}.withdrawals"), withdrawals);
            r.leaf(format!("{path}.policy"), policy.as_ref());
        }
        GovAction::NoConfidence(prev) => {
            tag(r, "no_confidence");
            previous(r, prev);
        }
        GovAction::UpdateCommittee(prev, removed, added, threshold) => {
            tag(r, "update_committee");
            previous(r, prev);
            read_keyed(r, &format!("{path}.remove"), removed, read_credential);
            read_keyed_map(
                r,
                &format!("{path}.add"),
                added,
                read_credential,
                |r, path, epoch| r.leaf(path.to_string(), epoch),
            );
            read_ratio(r, &format!("{path}.threshold"), threshold);
        }
        GovAction::NewConstitution(prev, constitution) => {
            tag(r, "new_constitution");
            previous(r, prev);
            read_anchor(r, &format!("{path}.anchor"), &constitution.anchor);
            r.leaf(
                format!("{path}.policy"),
                constitution.guardrail_script.as_ref(),
            );
        }
        GovAction::Information => tag(r, "info"),
    }
}

/// Adds the leaves of a proposal procedure at a path.
fn read_proposal(r: &mut Reading, path: &str, proposal: &ProposalProcedure) {
    let ProposalProcedure {
        deposit,
        reward_account,
        gov_action,
        anchor,
    } = proposal;
    r.leaf(format!("{path}.deposit"), deposit);
    r.leaf(format!("{path}.account"), reward_account);
    read_action(r, &format!("{path}.action"), gov_action);
    read_anchor(r, &format!("{path}.anchor"), anchor);
}

/// Adds the leaves of a voter at a path.
fn read_voter(r: &mut Reading, path: &str, voter: &Voter) {
    let (tag, credential) = match voter {
        Voter::ConstitutionalCommitteeKey(hash) => {
            ("committee", StakeCredential::AddrKeyhash(*hash))
        }
        Voter::ConstitutionalCommitteeScript(hash) => {
            ("committee", StakeCredential::ScriptHash(*hash))
        }
        Voter::DRepKey(hash) => ("drep", StakeCredential::AddrKeyhash(*hash)),
        Voter::DRepScript(hash) => ("drep", StakeCredential::ScriptHash(*hash)),
        Voter::StakePoolKey(hash) => {
            r.leaf(format!("{path}.tag"), "pool");
            return r.leaf(format!("{path}.hash"), hash);
        }
    };
    r.leaf(format!("{path}.tag"), tag);
    read_credential(r, &format!("{path}.cred"), &credential);
}

/// Adds the leaves of a vote at a path.
fn read_vote(r: &mut Reading, path: &str, vote: &VotingProcedure) {
    let choice = match vote.vote {
        Vote::No => "no",
        Vote::Yes => "yes",
        Vote::Abstain => "abstain",
    };
    r.leaf(format!("{path}.vote"), choice);
    read_optional_anchor(r, &format!("{path}.anchor"), &vote.anchor);
}

/// Reads the fields a transaction body and a sub transaction body both hold.
#[allow(clippy::too_many_arguments)]
fn read_shared_body_fields(
    r: &mut Reading,
    path: &str,
    inputs: &Set<TransactionInput>,
    reference_inputs: &Option<NonEmptySet<TransactionInput>>,
    outputs: &[TransactionOutput],
    certificates: &Option<NonEmptySet<Certificate>>,
    withdrawals: &Option<Withdrawals>,
    ttl: &Option<u64>,
    validity_interval_start: &Option<u64>,
    guards: &Option<Guards>,
    mint: &Option<Mint>,
    script_data_hash: &Option<Hash<32>>,
    auxiliary_data_hash: &Option<Hash<32>>,
    network_id: &Option<NetworkId>,
    voting_procedures: &Option<VotingProcedures>,
    proposal_procedures: &Option<NonEmptySet<ProposalProcedure>>,
    treasury_value: &Option<u64>,
    donation: &Option<PositiveCoin>,
    required_top_level_guards: &Option<RequiredTopLevelGuards>,
    direct_deposits: &Option<DirectDeposits>,
    account_balance_intervals: &Option<AccountBalanceIntervals>,
) {
    read_keyed(r, &format!("{path}.inputs"), inputs, read_input);
    read_keyed(
        r,
        &format!("{path}.reference_inputs"),
        reference_inputs.iter().flatten(),
        read_input,
    );
    for (i, output) in outputs.iter().enumerate() {
        read_output(r, &format!("{path}.outputs[{i}]"), output);
    }
    for (i, certificate) in certificates.iter().flatten().enumerate() {
        read_certificate(r, &format!("{path}.certs[{i}]"), certificate);
    }
    r.map(&format!("{path}.withdrawals"), withdrawals.iter().flatten());
    r.leaf(format!("{path}.ttl"), ttl.as_ref());
    r.leaf(format!("{path}.start"), validity_interval_start.as_ref());
    let guards: Vec<StakeCredential> = match guards {
        Some(Guards::AddrKeyhashes(hashes)) => hashes
            .iter()
            .map(|hash| StakeCredential::AddrKeyhash(*hash))
            .collect(),
        Some(Guards::Credentials(credentials)) => credentials.to_vec(),
        None => vec![],
    };
    for (i, guard) in guards.iter().enumerate() {
        read_credential(r, &format!("{path}.guards[{i}]"), guard);
    }
    for (policy, assets) in mint.iter().flatten() {
        r.map(&format!("{path}.mint{{{}}}", policy.primitive()), assets);
    }
    r.leaf(
        format!("{path}.script_data_hash"),
        script_data_hash.as_ref(),
    );
    r.leaf(format!("{path}.aux_hash"), auxiliary_data_hash.as_ref());
    r.leaf(format!("{path}.network"), network_id.as_ref());
    read_keyed_map(
        r,
        &format!("{path}.votes"),
        voting_procedures.iter().flatten(),
        read_voter,
        |r, path, votes| read_keyed_map(r, path, votes, read_action_id, read_vote),
    );
    for (i, proposal) in proposal_procedures.iter().flatten().enumerate() {
        read_proposal(r, &format!("{path}.proposals[{i}]"), proposal);
    }
    r.leaf(format!("{path}.treasury"), treasury_value.as_ref());
    match donation {
        Some(donation) => r.leaf(format!("{path}.donation"), donation),
        None => r.leaf(format!("{path}.donation"), 0u64),
    }
    read_keyed_map(
        r,
        &format!("{path}.top_guards"),
        required_top_level_guards.iter().flatten(),
        read_credential,
        |r, path, guard| match guard {
            Nullable::Some(data) => read_data(r, path, data),
            _ => r.absent(path.to_string()),
        },
    );
    r.map(
        &format!("{path}.deposits"),
        direct_deposits.iter().flatten(),
    );
    read_intervals(
        r,
        &format!("{path}.balance_intervals"),
        account_balance_intervals.iter().flatten(),
    );
}

/// Adds the leaves of each account balance interval of a map at a path, under the bytes of its account.
fn read_intervals<'a>(
    r: &mut Reading,
    path: &str,
    intervals: impl IntoIterator<Item = (&'a RewardAccount, &'a AccountBalanceInterval)>,
) {
    for (account, interval) in intervals {
        let path = format!("{path}{{{}}}", account.primitive());
        let (tag, bounds) = match interval {
            AccountBalanceInterval::LowerBound(lower) => ("lower", vec![("lower", lower)]),
            AccountBalanceInterval::UpperBound(upper) => ("upper", vec![("upper", upper)]),
            AccountBalanceInterval::Bounded(lower, upper) => {
                ("both", vec![("lower", lower), ("upper", upper)])
            }
            AccountBalanceInterval::Exact(coin) => ("exact", vec![("coin", coin)]),
        };
        r.leaf(format!("{path}.tag"), tag);
        for (name, coin) in bounds {
            r.leaf(format!("{path}.{name}"), coin);
        }
    }
}

/// Adds the leaves of a transaction body at a path.
fn read_body(r: &mut Reading, path: &str, body: &TransactionBody) {
    let TransactionBody {
        inputs,
        outputs,
        fee,
        ttl,
        certificates,
        withdrawals,
        auxiliary_data_hash,
        validity_interval_start,
        mint,
        script_data_hash,
        collateral,
        guards,
        network_id,
        collateral_return,
        total_collateral,
        reference_inputs,
        voting_procedures,
        proposal_procedures,
        treasury_value,
        donation,
        sub_transactions,
        required_top_level_guards,
        direct_deposits,
        account_balance_intervals,
        starting_account_balance_intervals,
    } = body;
    read_shared_body_fields(
        r,
        path,
        inputs,
        reference_inputs,
        outputs,
        certificates,
        withdrawals,
        ttl,
        validity_interval_start,
        guards,
        mint,
        script_data_hash,
        auxiliary_data_hash,
        network_id,
        voting_procedures,
        proposal_procedures,
        treasury_value,
        donation,
        required_top_level_guards,
        direct_deposits,
        account_balance_intervals,
    );
    r.leaf(format!("{path}.fee"), fee);
    read_keyed(
        r,
        &format!("{path}.collateral"),
        collateral.iter().flatten(),
        read_input,
    );
    match collateral_return {
        Some(output) => read_output(r, &format!("{path}.collateral_return"), output),
        None => r.absent(format!("{path}.collateral_return")),
    }
    r.leaf(
        format!("{path}.total_collateral"),
        total_collateral.as_ref(),
    );
    for (i, sub) in sub_transactions.iter().flatten().enumerate() {
        let SubTransaction {
            sub_transaction_body,
            transaction_witness_set,
            auxiliary_data,
        } = sub;
        r.leaf(
            format!("{path}.sub_txs[{i}].key"),
            Hasher::<256>::hash(sub_transaction_body.raw_cbor()),
        );
        read_sub_body(
            r,
            &format!("{path}.sub_txs[{i}].value.body"),
            sub_transaction_body,
        );
        read_witnesses(
            r,
            &format!("{path}.sub_txs[{i}].value.wits"),
            transaction_witness_set,
        );
        read_auxiliary_data(r, &format!("{path}.sub_txs[{i}].value.aux"), auxiliary_data);
    }
    read_intervals(
        r,
        &format!("{path}.starting_balance_intervals"),
        starting_account_balance_intervals.iter().flatten(),
    );
}

/// Adds the leaves of a sub transaction body at a path.
fn read_sub_body(r: &mut Reading, path: &str, body: &SubTransactionBody) {
    let SubTransactionBody {
        inputs,
        outputs,
        ttl,
        certificates,
        withdrawals,
        auxiliary_data_hash,
        validity_interval_start,
        mint,
        script_data_hash,
        guards,
        network_id,
        reference_inputs,
        voting_procedures,
        proposal_procedures,
        treasury_value,
        donation,
        required_top_level_guards,
        direct_deposits,
        account_balance_intervals,
    } = body;
    read_shared_body_fields(
        r,
        path,
        inputs,
        reference_inputs,
        outputs,
        certificates,
        withdrawals,
        ttl,
        validity_interval_start,
        guards,
        mint,
        script_data_hash,
        auxiliary_data_hash,
        network_id,
        voting_procedures,
        proposal_procedures,
        treasury_value,
        donation,
        required_top_level_guards,
        direct_deposits,
        account_balance_intervals,
    );
}

/// Adds the leaves of a witness set at a path.
fn read_witnesses(r: &mut Reading, path: &str, witnesses: &WitnessSet) {
    let WitnessSet {
        vkeywitness,
        native_script,
        bootstrap_witness,
        plutus_v1_script,
        plutus_data,
        redeemer,
        plutus_v2_script,
        plutus_v3_script,
        plutus_v4_script,
    } = witnesses;
    read_keyed(
        r,
        &format!("{path}.vkeys"),
        vkeywitness.iter().flatten(),
        |r, path, witness| {
            r.leaf(format!("{path}.vkey"), &witness.vkey);
            r.leaf(format!("{path}.sig"), &witness.signature);
        },
    );
    read_keyed(
        r,
        &format!("{path}.boots"),
        bootstrap_witness.iter().flatten(),
        |r, path, witness| {
            r.leaf(format!("{path}.key"), &witness.public_key);
            r.leaf(format!("{path}.sig"), &witness.signature);
            r.leaf(format!("{path}.chain_code"), &witness.chain_code);
            r.leaf(format!("{path}.attributes"), &witness.attributes);
        },
    );
    for script in native_script.iter().flatten() {
        let script_path = format!(
            "{path}.scripts{{{}}}",
            Hasher::<224>::hash_tagged(script.raw_cbor(), 0).primitive()
        );
        r.leaf(format!("{script_path}.tag"), "native");
        read_native_script(r, &format!("{script_path}.script"), script);
    }
    let plutus_path = |hash: Hash<28>| format!("{path}.scripts{{{}}}", hash.primitive());
    for script in plutus_v1_script.iter().flatten() {
        let hash = Hasher::<224>::hash_tagged(&script.0, 1);
        read_plutus_script::<1>(r, &plutus_path(hash), &script.0);
    }
    for script in plutus_v2_script.iter().flatten() {
        let hash = Hasher::<224>::hash_tagged(&script.0, 2);
        read_plutus_script::<2>(r, &plutus_path(hash), &script.0);
    }
    for script in plutus_v3_script.iter().flatten() {
        let hash = Hasher::<224>::hash_tagged(&script.0, 3);
        read_plutus_script::<3>(r, &plutus_path(hash), &script.0);
    }
    for script in plutus_v4_script.iter().flatten() {
        let hash = Hasher::<224>::hash_tagged(&script.0, 4);
        read_plutus_script::<4>(r, &plutus_path(hash), &script.0);
    }
    for datum in plutus_data.iter().flat_map(|data| data.iter()) {
        let hash = Hasher::<256>::hash(datum.raw_cbor());
        read_data(r, &format!("{path}.datums{{{}}}", hash.primitive()), datum);
    }
    read_keyed_map(
        r,
        &format!("{path}.redeemers"),
        redeemer.iter().flat_map(|redeemers| redeemers.iter()),
        |r, path, key| {
            let tag = match key.tag {
                RedeemerTag::Spend => "spend",
                RedeemerTag::Mint => "mint",
                RedeemerTag::Cert => "cert",
                RedeemerTag::Reward => "reward",
                RedeemerTag::Vote => "vote",
                RedeemerTag::Propose => "propose",
                RedeemerTag::Guarding => "guard",
            };
            r.leaf(format!("{path}.tag"), tag);
            r.leaf(format!("{path}.index"), key.index.to_string());
        },
        |r, path, value| {
            read_data(r, &format!("{path}.data"), &value.data);
            r.leaf(format!("{path}.units.mem"), value.ex_units.mem.to_string());
            r.leaf(
                format!("{path}.units.steps"),
                value.ex_units.steps.to_string(),
            );
        },
    );
}

/// Adds the leaves of a metadata value at a path, a list or a map by its items and any other value whole.
fn read_metadatum(r: &mut Reading, path: &str, value: &Metadatum) {
    match value {
        Metadatum::Array(items) => {
            r.leaf(format!("{path}.tag"), "list");
            for (i, item) in items.iter().enumerate() {
                read_metadatum(r, &format!("{path}.items[{i}]"), item);
            }
        }
        Metadatum::Map(entries) => {
            r.leaf(format!("{path}.tag"), "map");
            for (i, (key, value)) in entries.iter().enumerate() {
                read_metadatum(r, &format!("{path}.entries[{i}][0]"), key);
                read_metadatum(r, &format!("{path}.entries[{i}][1]"), value);
            }
        }
        Metadatum::Int(int) => r.leaf(path.to_string(), int),
        Metadatum::Bytes(bytes) => r.leaf(path.to_string(), bytes),
        Metadatum::Text(text) => r.leaf(path.to_string(), text),
    }
}

/// Adds the leaves of auxiliary data at a path.
fn read_auxiliary_data(r: &mut Reading, path: &str, data: &Nullable<KeepRaw<AuxiliaryData>>) {
    let Nullable::Some(data) = data else {
        return r.absent(path.to_string());
    };
    let (metadata, native, plutus): (_, &[NativeScript], [(&str, Vec<&Bytes>); 4]) = match &**data {
        AuxiliaryData::Shelley(metadata) => (Some(metadata), &[], Default::default()),
        AuxiliaryData::ShelleyMa(ShelleyMaAuxiliaryData {
            transaction_metadata,
            auxiliary_scripts,
        }) => (
            Some(transaction_metadata),
            auxiliary_scripts.as_deref().unwrap_or_default(),
            Default::default(),
        ),
        AuxiliaryData::PostAlonzo(PostAlonzoAuxiliaryData {
            metadata,
            native_scripts,
            plutus_v1_scripts,
            plutus_v2_scripts,
            plutus_v3_scripts,
            plutus_v4_scripts,
        }) => (
            metadata.as_ref(),
            native_scripts.as_deref().unwrap_or_default(),
            [
                (
                    "plutus_v1",
                    plutus_v1_scripts.iter().flatten().map(|s| &s.0).collect(),
                ),
                (
                    "plutus_v2",
                    plutus_v2_scripts.iter().flatten().map(|s| &s.0).collect(),
                ),
                (
                    "plutus_v3",
                    plutus_v3_scripts.iter().flatten().map(|s| &s.0).collect(),
                ),
                (
                    "plutus_v4",
                    plutus_v4_scripts.iter().flatten().map(|s| &s.0).collect(),
                ),
            ],
        ),
    };
    for (label, value) in metadata.into_iter().flatten() {
        read_metadatum(
            r,
            &format!("{path}.metadata{{{}}}", label.primitive()),
            value,
        );
    }
    for (i, script) in native.iter().enumerate() {
        read_native_script(r, &format!("{path}.native[{i}]"), script);
    }
    for (language, scripts) in plutus {
        for (i, script) in scripts.into_iter().enumerate() {
            r.leaf(
                format!("{path}.plutus{{{}}}[{i}]", language.primitive()),
                hex::encode(&**script),
            );
        }
    }
}

/// Adds the leaves of a transaction at a path.
fn read_transaction(
    r: &mut Reading,
    path: &str,
    body: &KeepRaw<TransactionBody>,
    witnesses: &WitnessSet,
    valid: bool,
    auxiliary_data: &Nullable<KeepRaw<AuxiliaryData>>,
) {
    r.leaf(format!("{path}.id"), Hasher::<256>::hash(body.raw_cbor()));
    read_body(r, &format!("{path}.body"), body);
    read_witnesses(r, &format!("{path}.wits"), witnesses);
    r.leaf(format!("{path}.valid"), valid);
    read_auxiliary_data(r, &format!("{path}.aux"), auxiliary_data);
}

/// Adds the leaves of a block header at a path, all but its hash.
fn read_header(r: &mut Reading, path: &str, header: &Header) {
    let Header {
        header_body,
        body_signature,
    } = header;
    let HeaderBody {
        block_number,
        slot,
        prev_hash,
        issuer_vkey,
        vrf_vkey,
        vrf_result: VrfCert(vrf_output, vrf_proof),
        block_body_size,
        block_body_hash,
        operational_cert:
            OperationalCert {
                operational_cert_hot_vkey,
                operational_cert_sequence_number,
                operational_cert_kes_period,
                operational_cert_sigma,
            },
        header_version_info,
        block_body_contains_leios_cert,
        eb_references_announcement,
    } = &**header_body;
    r.leaf(format!("{path}.block_no"), block_number);
    r.leaf(format!("{path}.slot"), slot);
    r.leaf(format!("{path}.prev"), prev_hash);
    r.leaf(format!("{path}.issuer_vk"), issuer_vkey);
    r.leaf(format!("{path}.vrf_vk"), vrf_vkey);
    r.leaf(format!("{path}.vrf_output"), vrf_output);
    r.leaf(format!("{path}.vrf_proof"), vrf_proof);
    let leader_output: [u8; 32] = header_body
        .leader_vrf_output()
        .try_into()
        .unwrap_or_else(|output: Vec<u8>| panic!("leader_vrf_output() of {} bytes", output.len()));
    r.leaf(format!("{path}.leader_value"), leader_value(&leader_output));
    let Nonce { variant, hash } = nonce_value(&header_body.nonce_vrf_output());
    let constructor: u8 = match variant {
        NonceVariant::NeutralNonce => 0,
        NonceVariant::Nonce => 1,
    };
    r.leaf(format!("{path}.nonce_value[0]"), constructor);
    if let Some(hash) = hash {
        r.leaf(format!("{path}.nonce_value[1]"), hash);
    }
    r.leaf(format!("{path}.body_size"), block_body_size);
    r.leaf(format!("{path}.body_hash"), block_body_hash);
    r.leaf(format!("{path}.ocert_hot_vk"), operational_cert_hot_vkey);
    r.leaf(format!("{path}.ocert_n"), operational_cert_sequence_number);
    r.leaf(
        format!("{path}.ocert_kes_period"),
        operational_cert_kes_period,
    );
    r.leaf(format!("{path}.ocert_sigma"), operational_cert_sigma);
    let HeaderVersionInfo {
        highest_supported_major_version,
        self_reported_software_tag,
    } = header_version_info;
    r.leaf(
        format!("{path}.version.major"),
        highest_supported_major_version.to_string(),
    );
    r.leaf(
        format!("{path}.version.tag"),
        self_reported_software_tag.to_string(),
    );
    r.leaf(format!("{path}.leios_cert"), block_body_contains_leios_cert);
    match Option::<&EbReferencesAnnouncement>::from(eb_references_announcement.as_ref()) {
        Some(EbReferencesAnnouncement { eb_hash, eb_size }) => {
            r.leaf(format!("{path}.eb.hash"), eb_hash);
            r.leaf(format!("{path}.eb.size"), eb_size.to_string());
        }
        None => r.absent(format!("{path}.eb")),
    }
    r.leaf(format!("{path}.sig"), body_signature);
}

/// The leaves of a generated value as pallas reads it, by the kind its name starts with.
fn pallas_reading(name: &str, bytes: &'static [u8]) -> Reading {
    let mut r = Reading::default();
    match name.split('-').next() {
        Some("tx") => {
            let BlockTransaction {
                transaction_body,
                transaction_witness_set,
                auxiliary_data,
                success,
            } = decode_all(bytes);
            read_transaction(
                &mut r,
                "$",
                &transaction_body,
                &transaction_witness_set,
                success,
                &auxiliary_data,
            );
        }
        Some("body") => {
            let body: KeepRaw<TransactionBody> = decode_all(bytes);
            r.leaf("$.id".to_string(), Hasher::<256>::hash(body.raw_cbor()));
            read_body(&mut r, "$", &body);
        }
        Some("wits") => read_witnesses(&mut r, "$", &decode_all(bytes)),
        Some("ppu") => read_parameter_update(&mut r, "$", &decode_all(bytes)),
        Some("block") => {
            let Block {
                header,
                block_body:
                    BlockBody {
                        transactions,
                        leios_certificate,
                        peras_certificate,
                    },
            } = decode_all(bytes);
            read_header(&mut r, "$.header", &header);
            for (i, transaction) in transactions.iter().enumerate() {
                let BlockTransaction {
                    transaction_body,
                    transaction_witness_set,
                    auxiliary_data,
                    success,
                } = transaction;
                read_transaction(
                    &mut r,
                    &format!("$.txs[{i}]"),
                    transaction_body,
                    transaction_witness_set,
                    *success,
                    auxiliary_data,
                );
            }
            match &leios_certificate {
                Nullable::Some(LeiosCertificate { signers, signature }) => {
                    r.leaf("$.leios_cert.signers".to_string(), signers);
                    r.leaf("$.leios_cert.signature".to_string(), signature);
                }
                Nullable::Null | Nullable::Undefined => r.absent("$.leios_cert".to_string()),
            }
            r.leaf(
                "$.peras_cert".to_string(),
                Option::<&Bytes>::from(peras_certificate.as_ref()),
            );
        }
        Some("eb") => {
            let block: EndorserBlock = decode_all(bytes);
            for (i, (hash, size)) in block.iter().enumerate() {
                r.leaf(format!("$[{i}].key"), hash);
                r.leaf(format!("$[{i}].value"), size);
            }
        }
        _ => panic!("{name} names no kind of generated value"),
    }
    r
}

/// The values at each path of a reading, sorted, by path, with each entry under a composite key named by its leaves.
fn values_by_path(leaves: Vec<(String, Primitive)>) -> BTreeMap<String, Vec<Primitive>> {
    let mut by_path = BTreeMap::<_, Vec<_>>::new();
    for (path, value) in by_content(leaves) {
        by_path.entry(path).or_default().push(value);
    }
    for values in by_path.values_mut() {
        values.sort();
    }
    by_path
}

/// The values at a path, written for a message.
fn written(values: Option<&Vec<Primitive>>) -> String {
    match values {
        Some(values) => values
            .iter()
            .map(Primitive::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        None => "nothing".to_string(),
    }
}

#[test]
fn generated_values_read_as_the_ledger_reads_them() {
    assert_eq!(
        generated_readings_commit(),
        copied_from(DEFS_CDDL),
        "the generated values were read at another ledger commit than the one defs.cddl names"
    );
    let values = generated_values(include_str!(
        "../../../test_data/dijkstra-generated-values.txt"
    ));
    let mut readings = generated_readings(include_str!(
        "../../../test_data/dijkstra-generated-readings.txt"
    ));
    let unknown = readings
        .keys()
        .filter(|name| !values.contains_key(*name))
        .collect::<Vec<_>>();
    assert!(
        unknown.is_empty(),
        "readings of no generated value: {unknown:?}"
    );

    let mut differences = BTreeSet::new();
    let mut unexplained = vec![];
    for (name, value_hex) in &values {
        let ledger = values_by_path(
            readings
                .remove(name)
                .unwrap_or_default()
                .into_iter()
                .filter(|(path, _)| !UNCOMPUTED_PATHS.contains(&path.as_str()))
                .collect(),
        );
        let pallas = values_by_path(pallas_reading(name, generated(value_hex)).leaves);
        let paths = ledger.keys().chain(pallas.keys()).collect::<BTreeSet<_>>();
        for path in paths {
            let (ledger, pallas) = (ledger.get(path), pallas.get(path));
            if ledger == pallas {
                continue;
            }
            differences.insert((*name, path.to_string()));
            if !KNOWN_DIFFERENCES
                .iter()
                .any(|known| known.value == *name && known.path == *path)
            {
                unexplained.push(format!(
                    "{name} {path}: the ledger reads {}, pallas reads {}",
                    written(ledger),
                    written(pallas)
                ));
            }
        }
    }
    assert!(
        unexplained.is_empty(),
        "pallas reads these generated values differently from the ledger:\n{}",
        unexplained.join("\n")
    );

    let stale = KNOWN_DIFFERENCES
        .iter()
        .filter(|known| !differences.contains(&(known.value, known.path.to_string())))
        .map(|known| {
            format!(
                "{} {}: {}, accepted by {}",
                known.value, known.path, known.reason, known.accepted_by
            )
        })
        .collect::<Vec<_>>();
    assert!(
        stale.is_empty(),
        "these known differences no longer show, so remove them:\n{}",
        stale.join("\n")
    );
}
